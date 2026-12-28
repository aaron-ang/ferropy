//! Exception groups, which `except*` splits and merges.

use std::{fmt, mem, rc::Rc, vec};

use crate::{AnyObject, Attribute, Description, Handle, Instance, Object, PyList, PyTuple, Value};

use super::{Exception, ExceptionKind, Raisable, Repr, Result, line};

// An instance of `BaseExceptionGroup` or `ExceptionGroup`.
pub(crate) struct Group {
    kind: ExceptionKind,
    raisable: Raisable,
    message: String,
    exceptions: Attribute<PyTuple>,
    // Stands for the traceback that CPython keeps on an exception. A `raise`
    // statement that names the group sets a new mark, and `split` copies the
    // mark, so `except*` can tell a group raised again from a new one.
    raised: Attribute<Rc<()>>,
}

impl Instance for Group {
    const CLASS: &'static Description = ExceptionKind::BaseExceptionGroup.class();

    fn class(&self) -> &'static Description {
        self.kind.class()
    }

    fn raisable(&self) -> Option<&Raisable> {
        Some(&self.raisable)
    }

    fn release(&self, values: &mut Vec<Value>) {
        self.raisable.release(values);
        self.exceptions.release(values);
    }
}

impl Group {
    /// The group that `object` is, if it is one.
    pub(crate) fn of(object: &AnyObject) -> Option<Object<Self>> {
        Object::<Self>::downcast(object)
    }

    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    pub(crate) fn children(&self) -> PyTuple {
        self.exceptions
            .found()
            .unwrap_or_else(|| PyTuple::new(Vec::new()))
    }

    // Whether the arguments keep the exceptions in a list, which `repr` shows
    // with brackets.
    pub(crate) fn shows_list(&self) -> bool {
        matches!(self.raisable.args().values(), [_, Value::List(_)])
    }

    // The mark that the last `raise` of the group left.
    pub(super) fn mark(&self) -> Option<Rc<()>> {
        self.raised.found()
    }

    pub(super) fn cause(&self) -> Option<Exception> {
        self.raisable.cause()
    }

    // The text that `str` gives the group.
    pub(crate) fn summary(&self) -> String {
        let count = self.children().values().len();
        let plural = if count == 1 { "" } else { "s" };
        format!("{} ({count} sub-exception{plural})", self.message)
    }

    pub(super) fn members(&self) -> Vec<AnyObject> {
        self.children()
            .values()
            .iter()
            .filter_map(|value| match value {
                Value::Object(object) => Some(object.clone()),
                _ => None,
            })
            .collect()
    }

    /// Write the exceptions nested in the group after its own line, each on
    /// a line indented two spaces more than its parent, in depth-first order.
    pub(crate) fn write_nested(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut pending: Vec<(AnyObject, usize)> = self
            .members()
            .into_iter()
            .rev()
            .map(|object| (object, 1))
            .collect();
        while let Some((object, depth)) = pending.pop() {
            let text = line(
                object.class(),
                &Exception(Repr::Object(object.clone())).message(),
            );
            let indent = "  ".repeat(depth);
            for part in text.split('\n') {
                f.write_str("\n")?;
                f.write_str(&indent)?;
                f.write_str(part)?;
            }
            if let Some(group) = Group::of(&object) {
                let children = group.members().into_iter().rev();
                pending.extend(children.map(|child| (child, depth + 1)));
            }
        }
        Ok(())
    }
}

// A group of the exceptions that `source` holds in `items`, with the mark and
// cause that `source` has, or nothing when `items` is empty.
fn part(source: &Object<Group>, items: Vec<Value>) -> Result<Option<Exception>> {
    if items.is_empty() {
        return Ok(None);
    }
    let part = Exception::from(source.clone()).derive(Value::List(PyList::new(items)))?;
    let copy = part.group_of()?;
    copy.raised.replace(source.raised.found());
    copy.raisable.set_cause(source.raisable.cause());
    Ok(Some(part))
}

// A group being split. `matched` and `rest` collect what the members that
// are visited so far gave to each side.
struct Split {
    group: Object<Group>,
    children: vec::IntoIter<AnyObject>,
    matched: Vec<Value>,
    rest: Vec<Value>,
}

impl Split {
    fn new(group: Object<Group>) -> Self {
        let children = group.members().into_iter();
        Self {
            group,
            children,
            matched: Vec::new(),
            rest: Vec::new(),
        }
    }

    fn push(&mut self, matched: Option<Exception>, rest: Option<Exception>) {
        self.matched.extend(matched.map(Value::from));
        self.rest.extend(rest.map(Value::from));
    }

    fn finish(self) -> Result<(Option<Exception>, Option<Exception>)> {
        let matched = part(&self.group, self.matched)?;
        Ok((matched, part(&self.group, self.rest)?))
    }
}

// The members of `root` that `matches` selects, and the rest. A group that
// `matches` selects is itself the part, as it is; any other group is split
// into new groups.
pub(super) fn parts(
    root: Object<Group>,
    matches: &impl Fn(&Exception) -> bool,
) -> Result<(Option<Exception>, Option<Exception>)> {
    let whole = Exception::from(root.clone());
    if matches(&whole) {
        return Ok((Some(whole), None));
    }
    // The groups that contain `current`, outermost first. Nesting depth
    // costs heap, not stack.
    let mut outer: Vec<Split> = Vec::new();
    let mut current = Split::new(root);
    loop {
        let Some(object) = current.children.next() else {
            let (selected, others) = current.finish()?;
            let Some(mut parent) = outer.pop() else {
                return Ok((selected, others));
            };
            parent.push(selected, others);
            current = parent;
            continue;
        };
        let chosen = matches(&Exception(Repr::Object(object.clone())));
        match Group::of(&object) {
            Some(nested) if !chosen => {
                outer.push(mem::replace(&mut current, Split::new(nested)));
            }
            _ if chosen => current.matched.push(Value::Object(object)),
            _ => current.rest.push(Value::Object(object)),
        }
    }
}

fn optional(exception: Option<Exception>) -> Value {
    exception.map_or(Value::None, Value::from)
}

impl Exception {
    /// The exception that calling the group class `kind` with `arguments`
    /// makes: a message and a sequence of exceptions.
    ///
    /// # Errors
    /// Raises a type error for an argument of the wrong kind or count, or for
    /// an `ExceptionGroup` with an item that is not an `Exception`. Raises a
    /// value error for an empty sequence or an item that is not an exception.
    pub fn group(kind: ExceptionKind, arguments: impl IntoIterator<Item = Value>) -> Result<Self> {
        let arguments: Vec<Value> = arguments.into_iter().collect();
        let [message, sequence]: [Value; 2] = arguments.try_into().map_err(|_| {
            raise!(
                TypeError,
                "an exception group takes a message and a sequence"
            )
        })?;
        let text = match &message {
            Value::Str(text) => text.clone(),
            _ => {
                return Err(raise!(
                    TypeError,
                    "the message of an exception group must be a string"
                ));
            }
        };
        let items = match &sequence {
            Value::List(_) | Value::Tuple(_) | Value::Str(_) | Value::Bytes(_) => {
                sequence.clone().elements().unwrap_or_default()
            }
            _ => {
                return Err(raise!(
                    TypeError,
                    "the exceptions of an exception group must be a sequence"
                ));
            }
        };
        if items.is_empty() {
            return Err(raise!(
                ValueError,
                "an exception group needs at least one exception"
            ));
        }
        let mut exceptions = Vec::with_capacity(items.len());
        for (index, item) in items.into_iter().enumerate() {
            match item {
                Value::Object(object) if object.raisable().is_some() => exceptions.push(object),
                _ => {
                    return Err(raise!(
                        ValueError,
                        "item {index} of the exceptions is not an exception"
                    ));
                }
            }
        }
        let base = ExceptionKind::Exception.class();
        let all_exceptions = exceptions
            .iter()
            .all(|object| object.class().inherits(base));
        let kind = match kind {
            ExceptionKind::ExceptionGroup if !all_exceptions => {
                return Err(raise!(
                    TypeError,
                    "an ExceptionGroup takes only Exception instances"
                ));
            }
            ExceptionKind::BaseExceptionGroup if all_exceptions => ExceptionKind::ExceptionGroup,
            kind => kind,
        };
        let exceptions = match &sequence {
            Value::Tuple(tuple) => tuple.clone(),
            _ => PyTuple::new(exceptions.into_iter().map(Value::Object).collect()),
        };
        let raisable = Raisable::default();
        raisable.initialize(kind, vec![message, sequence]);
        let group = Group {
            kind,
            raisable,
            message: text,
            exceptions: Attribute::default(),
            raised: Attribute::default(),
        };
        group.exceptions.set(exceptions);
        group.raised.set(Rc::new(()));
        Ok(Self::from(Object::new(group)))
    }

    pub(super) fn group_object(&self) -> Option<Object<Group>> {
        match &self.0 {
            Repr::Object(object) => Group::of(object),
            _ => None,
        }
    }

    fn group_of(&self) -> Result<Object<Group>> {
        self.group_object()
            .ok_or_else(|| raise!(TypeError, "expected an exception group"))
    }

    /// The message that the group was made with.
    ///
    /// # Errors
    /// Raises a type error if the exception is not a group.
    pub fn group_message(&self) -> Result<String> {
        Ok(self.group_of()?.message.clone())
    }

    /// The exceptions that the group holds, in order.
    ///
    /// # Errors
    /// Raises a type error if the exception is not a group.
    pub fn exceptions(&self) -> Result<PyTuple> {
        Ok(self.group_of()?.children())
    }

    /// A group with this group's message that holds `exceptions`, as
    /// `derive` gives it. The mark and cause are not copied.
    ///
    /// # Errors
    /// Raises a type error if the exception is not a group, and what
    /// [`Exception::group`] raises for `exceptions`.
    pub fn derive(&self, exceptions: Value) -> Result<Self> {
        let message = self.group_message()?;
        Self::group(
            ExceptionKind::BaseExceptionGroup,
            [Value::Str(message), exceptions],
        )
    }

    /// The part of the group that `matches` selects, and the rest, as a
    /// tuple of two values that are each a group or `None`.
    ///
    /// # Errors
    /// Raises a type error if the exception is not a group.
    pub fn split(&self, matches: impl Fn(&Self) -> bool) -> Result<PyTuple> {
        let (found, rest) = parts(self.group_of()?, &matches)?;
        Ok(PyTuple::new(vec![optional(found), optional(rest)]))
    }

    /// The part of the group that `matches` selects, or `None`.
    ///
    /// # Errors
    /// Raises a type error if the exception is not a group.
    pub fn subgroup(&self, matches: impl Fn(&Self) -> bool) -> Result<Option<Self>> {
        Ok(parts(self.group_of()?, &matches)?.0)
    }

    /// The exception with a new mark, as a `raise` statement that names a
    /// group gives it. Any other exception is returned unchanged.
    #[must_use]
    pub fn raised_anew(self) -> Self {
        if let Repr::Object(object) = &self.0
            && let Some(group) = Group::of(object)
        {
            group.raised.set(Rc::new(()));
        }
        self
    }
}
