//! Container formatting on an explicit stack. Only containers on the current
//! path are recursive. A shared sibling must print in full each time.

use std::{collections::HashSet, result};

use crate::{PyDict, PyList, PyTuple, Python, RuntimeError, Value, strings};

// Every supported release defaults to sys.getrecursionlimit() == 1000.
// CPython's actual repr depth also depends on the call site and, since
// 3.14, the native stack size. Use the default as a portable resource limit.
const MAX_DEPTH: usize = 1000;

pub(crate) enum Error {
    Number(RuntimeError),
    Depth,
}

impl Error {
    pub(crate) fn exception(self, python: Python) -> RuntimeError {
        match self {
            Self::Number(error) => error,
            Self::Depth if python < Python::V3_14 => RuntimeError::new(
                "RecursionError: maximum recursion depth exceeded while getting the repr of an object",
            ),
            Self::Depth => {
                // CPython reports stack use in KiB. Our frames live on the heap.
                let used = MAX_DEPTH * size_of::<Frame>() / 1024;
                RuntimeError::owned(format!(
                    "RecursionError: Stack overflow (used {used} kB) while getting the repr of an object"
                ))
            }
        }
    }
}

type Result<T> = result::Result<T, Error>;

// A shared handle and the position of its next child. A dict alternates
// between keys and values, so a tuple key can itself suspend the walk.
enum Frame {
    List(PyList, usize),
    Tuple(PyTuple, usize),
    Dict(PyDict, usize),
}

impl Frame {
    fn id(&self) -> *const () {
        match self {
            Self::List(list, _) => list.id(),
            Self::Tuple(tuple, _) => tuple.id(),
            Self::Dict(dict, _) => dict.id(),
        }
    }

    fn brackets(&self) -> (char, char) {
        match self {
            Self::List(..) => ('[', ']'),
            Self::Tuple(..) => ('(', ')'),
            Self::Dict(..) => ('{', '}'),
        }
    }

    fn next(&mut self, out: &mut String) -> Result<Step> {
        let (index, len) = match self {
            Self::List(list, index) => (index, list.len()),
            Self::Tuple(tuple, index) => (index, tuple.values().len()),
            Self::Dict(dict, index) => (index, dict.len() * 2),
        };
        let i = *index;
        if i == len {
            if i == 1 && matches!(self, Self::Tuple(..)) {
                out.push(',');
            }
            out.push(self.brackets().1);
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
            Self::Dict(dict, _) => dict.with_item(i, |value| write(value, out)),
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
        Value::List(list) => return Ok(Step::Enter(Frame::List(list.clone(), 0))),
        Value::Dict(dict) => return Ok(Step::Enter(Frame::Dict(dict.clone(), 0))),
        Value::Tuple(tuple) => return Ok(Step::Enter(Frame::Tuple(tuple.clone(), 0))),
        number => {
            let number = number.as_number().expect("remaining kinds are numeric");
            out.push_str(&number.to_str().map_err(Error::Number)?);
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
                out.push(open);
                // Write `placeholder` for a container already being formatted, as CPython
                // does for a list or dict that contains itself.
                if !ids.insert(frame.id()) {
                    let placeholder = "...";
                    out.push_str(placeholder);
                    out.push(close);
                } else if active.len() == MAX_DEPTH {
                    return Err(Error::Depth);
                } else {
                    active.push(frame);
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
