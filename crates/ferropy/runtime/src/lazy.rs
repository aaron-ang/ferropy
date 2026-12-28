//! The builtins that yield items as the consumer asks for them, such as
//! `enumerate` and `zip`. Each step asks the iterables it reads for an item,
//! and holds no borrow while it does.

use std::cell::RefCell;

use crate::{Generator, PyInt, PyTuple, Result, Value, raise};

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
    Generator::lazy(move || zip_step(&passes, strict))
}

fn zip_step(passes: &[Generator], strict: bool) -> Option<Result<Value>> {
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
    Some(Ok(PyTuple::new(row).into()))
}

// The pass at `index` has ended. Without `strict` that ends `zip`. With it, the
// passes after the first must end too, and the passes before this one must
// not have ended.
fn ended(passes: &[Generator], index: usize, strict: bool) -> Option<Result<Value>> {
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

#[cfg(test)]
mod tests;
