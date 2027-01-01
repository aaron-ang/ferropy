//! Container formatting on an explicit stack, so nesting depth is not
//! limited. Only containers on the current path are recursive. A shared
//! sibling must print in full each time.
//!
//! The `__repr__` of an object can format a container again and change it, so
//! the containers being formatted are known to every walk of the thread, and
//! no walk keeps a borrow while it formats an object.

use std::{cell::RefCell, collections::HashSet, fmt::Write as _, result};

use crate::{
    AnyObject, GroupState, PyDict, PyList, PySlice, PyTuple, Result, Value, raise, strings,
};

// A shared handle and the position of its next child. A dict alternates
// between keys and values, so a tuple key can itself suspend the walk. A set
// formats the list of its elements, as `set_repr` does, and also keeps its
// identity. An exception with one argument writes it without the comma that a
// tuple of one element has.
enum Frame {
    List(PyList, usize),
    Tuple(PyTuple, usize),
    Slice(PySlice, usize),
    Exception(AnyObject, Value, usize),
    // The exceptions of a group, in a list or a tuple as its arguments have.
    // The list is new each time, but the tuple is the one the group stores, so
    // it is a container that can hold itself.
    Group {
        object: AnyObject,
        exceptions: PyTuple,
        index: usize,
        list: bool,
    },
    Dict(PyDict, Entries),
    Set(Vec<Value>, usize, Kind, *const ()),
}

// The place of a walk among the entries of a dict.
#[derive(Default)]
struct Entries {
    position: usize,
    started: bool,
    // The walk formats the value next.
    keyed: bool,
    // That value, when formatting the key could change the dict.
    value: Option<Value>,
}

#[derive(Clone, Copy)]
enum Kind {
    Set,
    FrozenSet,
    DictKeys,
    DictValues,
    DictItems,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::FrozenSet => "frozenset",
            Self::DictKeys => "dict_keys",
            Self::DictValues => "dict_values",
            Self::DictItems => "dict_items",
        }
    }
}

impl Frame {
    fn id(&self) -> *const () {
        match self {
            Self::List(list, _) => list.id(),
            Self::Tuple(tuple, _) => tuple.id(),
            Self::Slice(slice, _) => slice.id(),
            Self::Group {
                exceptions,
                list: false,
                ..
            } => exceptions.id(),
            Self::Exception(object, ..) | Self::Group { object, .. } => object.id(),
            Self::Dict(dict, _) => dict.id(),
            Self::Set(.., id) => *id,
        }
    }

    fn brackets(&self) -> (&'static str, &'static str) {
        match self {
            Self::List(..) => ("[", "]"),
            Self::Tuple(..) | Self::Exception(..) => ("(", ")"),
            Self::Slice(..) => ("slice(", ")"),
            Self::Group { list: false, .. } => ("(", "))"),
            Self::Group { list: true, .. } => ("[", "])"),
            Self::Dict(..) | Self::Set(_, _, Kind::Set, _) => ("{", "}"),
            Self::Set(_, _, Kind::FrozenSet, _) => ("frozenset({", "})"),
            Self::Set(_, _, Kind::DictKeys, _) => ("dict_keys([", "])"),
            Self::Set(_, _, Kind::DictValues, _) => ("dict_values([", "])"),
            Self::Set(_, _, Kind::DictItems, _) => ("dict_items([", "])"),
        }
    }

    fn is_exception(&self) -> bool {
        matches!(self, Self::Exception(..) | Self::Group { list: true, .. })
    }

    // What stands for a container inside itself, as in CPython.
    fn placeholder(&self) -> String {
        if let Self::Set(_, _, kind, _) = self {
            return match kind {
                Kind::Set | Kind::FrozenSet => format!("{}(...)", kind.name()),
                Kind::DictKeys | Kind::DictValues | Kind::DictItems => "...".to_owned(),
            };
        }
        let (open, close) = self.brackets();
        format!("{open}...{close}")
    }

    fn next(&mut self, out: &mut String) -> Step {
        let (index, len) = match self {
            Self::Dict(dict, entries) => {
                let step = entries.next(dict, out);
                if matches!(step, Step::Done) {
                    out.push('}');
                }
                return step;
            }
            Self::List(list, index) => (index, list.len()),
            Self::Tuple(tuple, index) => (index, tuple.values().len()),
            Self::Slice(slice, index) => (index, slice.values().len()),
            Self::Exception(.., index) => (index, 1),
            Self::Group {
                exceptions, index, ..
            } => (index, exceptions.values().len()),
            Self::Set(keys, index, ..) => (index, keys.len()),
        };
        let i = *index;
        if i >= len {
            if i == 1 && matches!(self, Self::Tuple(..) | Self::Group { list: false, .. }) {
                out.push(',');
            }
            out.push_str(self.brackets().1);
            return Step::Done;
        }
        *index += 1;
        if i > 0 {
            out.push_str(", ");
        }
        match self {
            Self::List(list, _) => write(&list.items()[i], out),
            Self::Tuple(tuple, _) => write(&tuple.values()[i], out),
            Self::Slice(slice, _) => write(&slice.values()[i], out),
            Self::Set(keys, ..) => write(&keys[i], out),
            Self::Exception(_, argument, _) => write(argument, out),
            Self::Group { exceptions, .. } => write(&exceptions.values()[i], out),
            Self::Dict(..) => unreachable!("dicts step through their entries"),
        }
    }
}

impl Entries {
    fn next(&mut self, dict: &PyDict, out: &mut String) -> Step {
        if self.keyed {
            self.keyed = false;
            out.push_str(": ");
            return match self.value.take() {
                Some(value) => write(&value, out),
                None => dict.with_entry_at(self.position - 1, |_, value| write(value, out)),
            };
        }
        let Some(position) = dict.entry_from(self.position) else {
            return Step::Done;
        };
        if self.started {
            out.push_str(", ");
        }
        (self.started, self.keyed, self.position) = (true, true, position + 1);
        dict.with_entry_at(position, |key, value| {
            let step = write(key, out);
            if !matches!(step, Step::Scalar(_)) {
                self.value = Some(value.clone());
            }
            step
        })
    }
}

enum Step {
    Enter(Frame),
    Object(AnyObject),
    Scalar(Result<()>),
    Done,
}

fn write(value: &Value, out: &mut String) -> Step {
    match value {
        Value::None => out.push_str("None"),
        Value::Str(s) => out.push_str(&strings::repr(s)),
        Value::Bytes(bytes) => out.push_str(&bytes.to_str()),
        Value::Range(range) => {
            return Step::Scalar(range.repr().map(|text| out.push_str(&text)));
        }
        Value::List(list) => return Step::Enter(Frame::List(list.clone(), 0)),
        Value::Dict(dict) => return Step::Enter(Frame::Dict(dict.clone(), Entries::default())),
        Value::Tuple(tuple) => return Step::Enter(Frame::Tuple(tuple.clone(), 0)),
        Value::Slice(slice) => return Step::Enter(Frame::Slice(slice.clone(), 0)),
        Value::Set(set) if set.len() == 0 => out.push_str("set()"),
        Value::FrozenSet(set) if set.len() == 0 => out.push_str("frozenset()"),
        Value::Set(set) => return Step::Enter(Frame::Set(set.keys(), 0, Kind::Set, set.id())),
        Value::FrozenSet(set) => {
            return Step::Enter(Frame::Set(set.keys(), 0, Kind::FrozenSet, set.id()));
        }
        Value::DictView(view) if view.is_empty() => out.push_str(match view.kind() {
            crate::View::Keys => "dict_keys([])",
            crate::View::Values => "dict_values([])",
            crate::View::Items => "dict_items([])",
        }),
        Value::DictView(view) => {
            let kind = match view.kind() {
                crate::View::Keys => Kind::DictKeys,
                crate::View::Values => Kind::DictValues,
                crate::View::Items => Kind::DictItems,
            };
            return Step::Enter(Frame::Set(view.snapshot(), 0, kind, view.id()));
        }
        Value::Object(object) => return Step::Object(object.clone()),
        Value::Function(function) => out.push_str(&function.repr()),
        Value::Class(class) => out.push_str(&class.repr()),
        Value::Coroutine(coroutine) => out.push_str(&coroutine.repr()),
        Value::AsyncGenerator(generator) => out.push_str(&generator.repr()),
        Value::Future(future) => out.push_str(&future.repr()),
        Value::Generator(generator) => out.push_str(&generator.repr()),
        Value::WeakRef(weak) => out.push_str(&weak.repr()),
        number => {
            let number = number.as_number().expect("remaining kinds are numeric");
            return Step::Scalar(number.to_str().map(|text| out.push_str(&text)));
        }
    }
    Step::Scalar(Ok(()))
}

thread_local! {
    // The containers and objects that the thread is formatting.
    static ACTIVE: RefCell<HashSet<*const ()>> = RefCell::default();
}

// Marks a container or an object as being formatted until this drops.
struct Mark(*const ());

impl Mark {
    // Return `None` when the thread is formatting it already.
    fn new(id: *const ()) -> Option<Self> {
        ACTIVE
            .with_borrow_mut(|active| active.insert(id))
            .then(|| Self(id))
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        ACTIVE.with_borrow_mut(|active| active.remove(&self.0));
    }
}

// A container that is being formatted. Only a container has a placeholder, so
// an exception has no mark.
struct Active {
    frame: Frame,
    _mark: Option<Mark>,
}

impl Active {
    // Start to format a container, unless the thread is formatting it.
    fn enter(frame: Frame) -> result::Result<Self, Frame> {
        if frame.is_exception() {
            return Ok(Self { frame, _mark: None });
        }
        match Mark::new(frame.id()) {
            mark @ Some(_) => Ok(Self { frame, _mark: mark }),
            None => Err(frame),
        }
    }
}

/// Format an object with `format`, or as `...` inside its own text.
pub(crate) fn once(object: &AnyObject, format: impl FnOnce() -> Result<String>) -> Result<String> {
    match Mark::new(object.id()) {
        Some(_mark) => format(),
        None => Ok("...".to_owned()),
    }
}

pub(crate) fn render(value: &Value) -> Result<String> {
    let mut out = String::new();
    let step = write(value, &mut out);
    walk(step, out)
}

/// Format an object as the `__repr__` that its class inherits from a built-in
/// class does.
pub(crate) fn inherited(object: &AnyObject) -> Result<String> {
    let mut out = String::new();
    let step = describe(object, &mut out);
    walk(step, out)
}

// Format an object whose class has no `__repr__` of its own.
fn describe(object: &AnyObject, out: &mut String) -> Step {
    let class = object.class();
    let Some(raisable) = object.raisable() else {
        let id = object.id().addr();
        write!(out, "<{}.{} object at {id:#x}>", class.module, class.name)
            .expect("writing to a string succeeds");
        return Step::Scalar(Ok(()));
    };
    out.push_str(class.name);
    if let Some(group) = object.group() {
        out.push('(');
        out.push_str(&strings::repr(&group.message()));
        out.push_str(", ");
        return Step::Enter(Frame::Group {
            object: object.clone(),
            exceptions: group.children(),
            index: 0,
            list: GroupState::shows_list(raisable),
        });
    }
    let args = raisable.args();
    Step::Enter(match args.values() {
        [only] => Frame::Exception(object.clone(), only.clone(), 0),
        _ => Frame::Tuple(args, 0),
    })
}

// Go on from `step` until everything it entered is written to `out`.
fn walk(mut step: Step, mut out: String) -> Result<String> {
    // The containers being formatted, outermost first.
    let mut stack = Vec::<Active>::new();
    let mut exceptions = HashSet::new();
    loop {
        match step {
            Step::Enter(frame) => {
                // Only a container ends the cycle that an exception is in.
                if frame.is_exception() && !exceptions.insert(frame.id()) {
                    let inner = stack.iter().rev().map(|active| &active.frame);
                    let mut cycle = inner.take_while(|other| other.id() != frame.id());
                    if cycle.all(Frame::is_exception) {
                        return Err(raise!(RecursionError, "maximum recursion depth exceeded"));
                    }
                }
                match Active::enter(frame) {
                    Ok(entered) => {
                        out.push_str(entered.frame.brackets().0);
                        stack.push(entered);
                    }
                    Err(frame) => out.push_str(&frame.placeholder()),
                }
            }
            Step::Object(object) => {
                if let Some(text) = object.own_repr()? {
                    out.push_str(&text);
                } else {
                    step = describe(&object, &mut out);
                    continue;
                }
            }
            Step::Scalar(written) => written?,
            Step::Done => {
                if let Some(Active { frame, .. }) = stack.pop().as_ref()
                    && frame.is_exception()
                {
                    exceptions.remove(&frame.id());
                }
            }
        }
        let Some(Active { frame, .. }) = stack.last_mut() else {
            return Ok(out);
        };
        step = frame.next(&mut out);
    }
}
