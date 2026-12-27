//! Container formatting on an explicit stack, so nesting depth is not
//! limited. Only containers on the current path are recursive. A shared
//! sibling must print in full each time.

use std::{collections::HashSet, fmt::Write as _};

use crate::{PyDict, PyList, PyTuple, Result, Value, strings};

// A shared handle and the position of its next child. A dict alternates
// between keys and values, so a tuple key can itself suspend the walk. It
// also keeps the position of its current entry among its slots. A set
// formats the list of its elements, as `set_repr` does, and is never on its
// own path because its elements are hashable.
enum Frame {
    List(PyList, usize),
    Tuple(PyTuple, usize),
    Dict(PyDict, usize, usize),
    Set(Vec<Value>, usize, Kind),
}

#[derive(Clone, Copy)]
enum Kind {
    Set,
    FrozenSet,
}

impl Frame {
    fn id(&self) -> *const () {
        match self {
            Self::List(list, _) => list.id(),
            Self::Tuple(tuple, _) => tuple.id(),
            Self::Dict(dict, ..) => dict.id(),
            Self::Set(keys, ..) => keys.as_ptr().cast(),
        }
    }

    fn brackets(&self) -> (&'static str, &'static str) {
        match self {
            Self::List(..) => ("[", "]"),
            Self::Tuple(..) => ("(", ")"),
            Self::Dict(..) | Self::Set(.., Kind::Set) => ("{", "}"),
            Self::Set(.., Kind::FrozenSet) => ("frozenset({", "})"),
        }
    }

    fn next(&mut self, out: &mut String) -> Result<Step> {
        let (index, len) = match self {
            Self::List(list, index) => (index, list.len()),
            Self::Tuple(tuple, index) => (index, tuple.values().len()),
            Self::Dict(dict, index, _) => (index, dict.len() * 2),
            Self::Set(keys, index, _) => (index, keys.len()),
        };
        let i = *index;
        if i == len {
            if i == 1 && matches!(self, Self::Tuple(..)) {
                out.push(',');
            }
            out.push_str(self.brackets().1);
            return Ok(Step::Done);
        }
        *index += 1;
        if matches!(self, Self::Dict(..)) && i % 2 == 1 {
            out.push_str(": ");
        } else if i > 0 {
            out.push_str(", ");
        }
        match self {
            Self::List(list, _) => write(&list.items()[i], out),
            Self::Tuple(tuple, _) => write(&tuple.values()[i], out),
            Self::Dict(dict, _, position) => dict.with_item(i, position, |value| write(value, out)),
            Self::Set(keys, ..) => write(&keys[i], out),
        }
    }
}

enum Step {
    Enter(Frame),
    Scalar,
    Done,
}

fn write(value: &Value, out: &mut String) -> Result<Step> {
    match value {
        Value::None => out.push_str("None"),
        Value::Str(s) => out.push_str(&strings::repr(s)),
        Value::Bytes(bytes) => out.push_str(&bytes.to_str()),
        Value::List(list) => return Ok(Step::Enter(Frame::List(list.clone(), 0))),
        Value::Dict(dict) => return Ok(Step::Enter(Frame::Dict(dict.clone(), 0, 0))),
        Value::Tuple(tuple) => return Ok(Step::Enter(Frame::Tuple(tuple.clone(), 0))),
        Value::Set(set) if set.len() == 0 => out.push_str("set()"),
        Value::FrozenSet(set) if set.len() == 0 => out.push_str("frozenset()"),
        Value::Set(set) => return Ok(Step::Enter(Frame::Set(set.keys(), 0, Kind::Set))),
        Value::FrozenSet(set) => {
            return Ok(Step::Enter(Frame::Set(set.keys(), 0, Kind::FrozenSet)));
        }
        Value::Object(object) => {
            let class = object.class();
            let id = object.id().addr();
            write!(out, "<{}.{} object at {id:#x}>", class.module, class.name)
                .expect("writing to a string succeeds");
        }
        Value::Function(function) => out.push_str(&function.repr()),
        number => {
            let number = number.as_number().expect("remaining kinds are numeric");
            out.push_str(&number.to_str()?);
        }
    }
    Ok(Step::Scalar)
}

pub(crate) fn render(value: &Value) -> Result<String> {
    let mut out = String::new();
    // `active` holds the containers being formatted, outermost first.
    let mut active = Vec::<Frame>::new();
    let mut ids = HashSet::new();
    let mut step = write(value, &mut out)?;
    loop {
        match step {
            Step::Enter(frame) => {
                let (open, close) = frame.brackets();
                out.push_str(open);
                // Write `placeholder` for a container already being formatted, as CPython
                // does for a list or dict that contains itself.
                if ids.insert(frame.id()) {
                    active.push(frame);
                } else {
                    let placeholder = "...";
                    out.push_str(placeholder);
                    out.push_str(close);
                }
            }
            Step::Scalar => {}
            Step::Done => {
                let frame = active.pop().expect("finished an open container");
                ids.remove(&frame.id());
            }
        }
        let Some(frame) = active.last_mut() else {
            return Ok(out);
        };
        step = frame.next(&mut out)?;
    }
}
