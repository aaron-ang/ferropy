//! The builtins that yield items as the consumer asks for them, such as
//! `enumerate` and `zip`. Each step asks the iterables it reads for an item,
//! and holds no borrow while it does.

use std::cell::RefCell;

use crate::{Generator, PyInt, PyTuple, Result, TryTruth, Value, raise};

/// `enumerate(iterable, start)`, which pairs each item of `pass` with an
/// index that starts at `start`. The index advances only after an item.
#[must_use]
pub fn enumerate(pass: Generator, start: PyInt) -> Generator {
    let index = RefCell::new(start);
    Generator::lazy(move || {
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
    Generator::lazy(move || zip_row(&passes, strict).map(|row| Ok(PyTuple::new(row?).into())))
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
    Ok(Generator::lazy(move || {
        zip_row(&passes, strict).map(|row| function(&mut row?))
    }))
}

/// `filter(function, iterable)`, which yields the items that `function` makes
/// true, or the items that are true when `function` is `None`.
#[must_use]
pub fn filter(function: Option<Callable>, pass: Generator) -> Generator {
    Generator::lazy(move || filter_step(function.as_ref(), &pass))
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
