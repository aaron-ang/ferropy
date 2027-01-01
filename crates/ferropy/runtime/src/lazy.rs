//! The builtins that yield items as the consumer asks for them, such as
//! `enumerate` and `zip`. Each step asks the iterables it reads for an item,
//! and holds no borrow while it does.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use crate::{
    Exception, ExceptionKind, Generator, PyBytes, PyDict, PyInt, PyList, PyTuple, Result, TryTruth,
    Value, View, compare, object::AnyObject, object::no_length, raise, range,
};

/// `enumerate(iterable, start)`, which pairs each item of `pass` with an
/// index that starts at `start`. The index advances only after an item.
#[must_use]
pub fn enumerate(pass: Generator, start: PyInt) -> Generator {
    let index = RefCell::new(start);
    Generator::lazy(&"enumerate", move || {
        let item = match pass.clone().next() {
            Some(Ok(item)) => item,
            other => return other,
        };
        let number = {
            let mut index = index.borrow_mut();
            let number = index.clone();
            *index = number.clone() + PyInt::from(1);
            number
        };
        Some(Ok(PyTuple::new(vec![number.into(), item]).into()))
    })
}

/// `zip(*iterables, strict=strict)`, which yields a tuple of an item of each
/// pass. It ends at the first pass that ends, after taking items from the
/// passes before it. With `strict`, the other passes must end then too.
#[must_use]
pub fn zip(passes: Vec<Generator>, strict: bool) -> Generator {
    Generator::lazy(&"zip", move || {
        zip_row(&passes, strict).map(|row| Ok(PyTuple::new(row?).into()))
    })
}

/// `map(function, *iterables, strict=strict)`, which yields `function` called
/// with an item of each pass, and ends as `zip` does. It needs at least one
/// pass, as `CPython` does.
///
/// # Errors
///
/// Raises `TypeError` when `passes` is empty.
pub fn map(function: Callable, passes: Vec<Generator>, strict: bool) -> Result<Generator> {
    if passes.is_empty() {
        return Err(raise!(TypeError, "map() must have at least two arguments."));
    }
    Ok(Generator::lazy(&"map", move || {
        zip_row(&passes, strict).map(|row| function(&mut row?))
    }))
}

/// `iter(function, sentinel)`, which yields what `function` returns until that
/// equals `sentinel` or `function` raises `StopIteration`. Either ends the
/// iterator for good and drops both values.
#[must_use]
pub fn calling(function: Callable, sentinel: Value) -> Generator {
    let source = RefCell::new(Some((Rc::new(function), sentinel)));
    Generator::lazy(&"callable_iterator", move || {
        let function = Rc::clone(&source.borrow().as_ref()?.0);
        let result = function(&mut []);
        drop(function);
        let item = match result {
            Ok(item) => item,
            Err(error) if error.is(ExceptionKind::StopIteration) => {
                drop(error);
                source.take();
                return None;
            }
            Err(error) => return Some(Err(error)),
        };
        // The call can have ended the iterator itself, which drops the sentinel.
        let sentinel = source.borrow().as_ref()?.1.clone();
        match compare::matches(&sentinel, &item) {
            Ok(true) => {}
            Ok(false) => return Some(Ok(item)),
            Err(error) => return Some(Err(error)),
        }
        drop(sentinel);
        // The function and the sentinel drop before the last result.
        source.take();
        None
    })
}

/// `filter(function, iterable)`, which yields the items that `function` makes
/// true, or the items that are true when `function` is `None`.
#[must_use]
pub fn filter(function: Option<Callable>, pass: Generator) -> Generator {
    Generator::lazy(&"filter", move || filter_step(function.as_ref(), &pass))
}

/// `reversed(dict.keys())`, `reversed(dict.values())` or `reversed(dict.items())`,
/// which read the entries from the last one back. A change to the keys raises
/// a runtime error.
#[must_use]
pub fn reversed_view(dict: &PyDict, view: View) -> Generator {
    Generator::container(view.reverse_iterator(), dict.reversed(view))
}

/// `reversed(range(start, end, step))`, which yields the integers of the range
/// from the last one back.
#[must_use]
pub fn reversed_range(start: PyInt, end: PyInt, step: i64) -> Generator {
    Generator::new(
        &"range_iterator",
        range::reversed(start, end, step).map(|item| Ok(Value::from(item))),
    )
}

/// `reversed(value)` for a value that is a list, tuple, string, bytes, dict or
/// object. A list is read live, so an item that it gains later is yielded. The
/// other values are immutable, and are read as the call starts.
///
/// # Errors
///
/// Raises `TypeError` for a value that is not reversible, and what the
/// `__reversed__`, `__len__` or `__getitem__` of an object raises.
pub fn reversed(value: Value) -> Result<Generator> {
    Ok(match value {
        Value::List(list) => reversed_list(list),
        Value::Dict(dict) => {
            Generator::container(View::Keys.reverse_iterator(), dict.reversed(View::Keys))
        }
        Value::Range(range) => Generator::new(
            &"range_iterator",
            range.reversed().map(|item| Ok(Value::from(item))),
        ),
        Value::DictView(view) => {
            Generator::container(view.kind().reverse_iterator(), view.reversed())
        }
        Value::Object(object) => reversed_object(object)?,
        Value::Tuple(tuple) => reversed_tuple(tuple),
        Value::Str(text) => reversed_str(text),
        Value::Bytes(bytes) => reversed_bytes(bytes),
        Value::Class(class) if let Some(members) = class.members() => reversed(members.into())?,
        other => return Err(not_reversible(other.type_name())),
    })
}

fn reversed_tuple(tuple: PyTuple) -> Generator {
    let cursor = Cell::new(tuple.values().len().checked_sub(1));
    Generator::lazy(&"reversed", move || {
        let index = cursor.get()?;
        cursor.set(index.checked_sub(1));
        Some(Ok(tuple.values()[index].clone()))
    })
}

fn reversed_str(text: String) -> Generator {
    let end = Cell::new(text.len());
    Generator::lazy(&"reversed", move || {
        let prefix = &text[..end.get()];
        let ch = prefix.chars().next_back()?;
        end.set(prefix.len() - ch.len_utf8());
        Some(Ok(Value::Str(ch.into())))
    })
}

fn reversed_bytes(bytes: PyBytes) -> Generator {
    let cursor = Cell::new(bytes.contents().len().checked_sub(1));
    Generator::lazy(&"reversed", move || {
        let index = cursor.get()?;
        cursor.set(index.checked_sub(1));
        Some(Ok(Value::Int(PyInt::from(i64::from(
            bytes.contents()[index],
        )))))
    })
}

// Read a list from its last item back. The list is read as it is at each
// step, and once an index is past its end the iteration has ended for good.
fn reversed_list(list: PyList) -> Generator {
    let cursor = Cell::new(list.len().checked_sub(1));
    Generator::lazy(&"list_reverseiterator", move || {
        let index = cursor.get()?;
        if index < list.len() {
            cursor.set(index.checked_sub(1));
            Some(Ok(list.items()[index].clone()))
        } else {
            cursor.set(None);
            None
        }
    })
}

// Call `__reversed__` if the class has one. Otherwise read the items of a
// sequence from its last index back. The length is read once, at the call.
fn reversed_object(object: AnyObject) -> Result<Generator> {
    if let Some(generator) = object.reversed()? {
        return Ok(generator);
    }
    if !object.subscriptable() {
        return Err(not_reversible(object.class().name));
    }
    let Some(length) = object.length()? else {
        return no_length(object.class().name);
    };
    let before = |index: PyInt| (index > PyInt::from(0)).then(|| index - PyInt::from(1));
    let cursor = RefCell::new(before(length));
    Ok(Generator::lazy(&"reversed", move || {
        let index = cursor.borrow().clone()?;
        match object.item(index.clone()) {
            Ok(Some(item)) => {
                *cursor.borrow_mut() = before(index);
                Some(Ok(item))
            }
            Ok(None) => {
                *cursor.borrow_mut() = None;
                None
            }
            // Any error ends the iteration, and only an error other than
            // `IndexError` or `StopIteration` reaches the caller.
            Err(error) => {
                *cursor.borrow_mut() = None;
                let ended =
                    error.is(ExceptionKind::IndexError) || error.is(ExceptionKind::StopIteration);
                (!ended).then_some(Err(error))
            }
        }
    }))
}

fn not_reversible(class: &str) -> Exception {
    raise!(TypeError, "'{class}' object is not reversible")
}

/// A function that a lazy builtin calls with the items of its passes.
pub type Callable = Box<dyn Fn(&mut [Value]) -> Result<Value>>;

// The next row of items, one from each pass, or `None` when `zip` ends.
fn zip_row(passes: &[Generator], strict: bool) -> Option<Result<Vec<Value>>> {
    if passes.is_empty() {
        return None;
    }
    let mut row = Vec::with_capacity(passes.len());
    for (index, pass) in passes.iter().enumerate() {
        match pass.clone().next() {
            Some(Ok(item)) => row.push(item),
            Some(Err(error)) => return Some(Err(error)),
            None => return ended(passes, index, strict),
        }
    }
    Some(Ok(row))
}

// The pass at `index` has ended. Without `strict` that ends `zip`. With it, the
// passes after the first must end too, and the passes before this one must
// not have ended.
fn ended(passes: &[Generator], index: usize, strict: bool) -> Option<Result<Vec<Value>>> {
    if !strict {
        return None;
    }
    if index > 0 {
        let argument = index + 1;
        return Some(Err(raise!(
            ValueError,
            "zip() argument {argument} is shorter than the arguments before it"
        )));
    }
    for (later, pass) in passes.iter().enumerate().skip(1) {
        match pass.clone().next() {
            Some(Ok(_)) => {
                let argument = later + 1;
                return Some(Err(raise!(
                    ValueError,
                    "zip() argument {argument} is longer than the first argument"
                )));
            }
            Some(Err(error)) => return Some(Err(error)),
            None => {}
        }
    }
    None
}

// The next item that the test keeps, which is the item itself when there is
// no function. The test runs with no borrow held.
fn filter_step(function: Option<&Callable>, pass: &Generator) -> Option<Result<Value>> {
    loop {
        let item = match pass.clone().next() {
            Some(Ok(item)) => item,
            other => return other,
        };
        let verdict = match function {
            Some(function) => function(&mut [item.clone()]).and_then(|value| value.try_truth()),
            None => item.try_truth(),
        };
        match verdict {
            Ok(true) => return Some(Ok(item)),
            Ok(false) => {}
            Err(error) => return Some(Err(error)),
        }
    }
}

#[cfg(test)]
mod tests;
