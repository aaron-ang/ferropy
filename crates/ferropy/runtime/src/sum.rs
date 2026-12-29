//! The `sum` builtin, which adds the items of a source to a start value.

use crate::{Complex64, Op, PyList, PyTuple, Python, Result, Source, Value, identity, raise};

// The outcome of a stage that adds items to a total of its own kind.
enum Step {
    // Every item was added.
    Done(Value),
    // An item that the stage does not add, and the total before it.
    Other(Value, Value),
}

// Neumaier's compensated sum, which CPython uses for a `float` total from
// Python 3.12 and for the parts of a `complex` total from Python 3.14.
struct Compensated {
    total: f64,
    compensation: f64,
}

impl Compensated {
    fn new(total: f64) -> Self {
        Self {
            total,
            compensation: 0.0,
        }
    }

    fn add(&mut self, x: f64) {
        let sum = self.total + x;
        if self.total.abs() >= x.abs() {
            self.compensation += (self.total - sum) + x;
        } else {
            self.compensation += (x - sum) + self.total;
        }
        self.total = sum;
    }

    // Add an integer, and report whether `item` is one that CPython adds in
    // this stage: any `int`, with compensation, from Python 3.14, and before
    // that a `bool` or an `int` that fits a machine word, without it.
    #[allow(clippy::cast_precision_loss)]
    fn add_integer(&mut self, item: &Value, python: Python) -> Result<bool> {
        if python >= Python::V3_14 {
            let Value::Int(n) = item else {
                return Ok(false);
            };
            self.add(n.float()?);
            return Ok(true);
        }
        let n = match item {
            Value::Int(n) => n.small(),
            Value::Bool(b) => Some(i64::from(*b)),
            _ => None,
        };
        if let Some(n) = n {
            self.total += n as f64;
        }
        Ok(n.is_some())
    }

    // The total with its compensation, which is left out when it is zero or
    // not finite, so that it cannot turn an infinity into NaN.
    fn finish(self) -> f64 {
        if self.compensation != 0.0 && self.compensation.is_finite() {
            self.total + self.compensation
        } else {
            self.total
        }
    }
}

impl Source {
    /// Add the items of the source to `start`, as the `sum` builtin does.
    /// A list or tuple start joins the items, which must be of its type.
    ///
    /// # Errors
    ///
    /// Raises `TypeError` for a `str` or `bytes` start, and for an item that
    /// cannot be added to the total. Raises what iteration raises.
    pub fn sum(self, start: Value, python: Python) -> Result<Value> {
        let mut items = self.start()?;
        match start {
            Value::Str(_) => {
                return Err(raise!(
                    TypeError,
                    "sum() can't sum str [use ''.join(seq) instead]"
                ));
            }
            Value::Bytes(_) => {
                return Err(raise!(
                    TypeError,
                    "sum() can't sum bytes [use b''.join(seq) instead]"
                ));
            }
            _ => {}
        }
        match start {
            Value::List(start) => concatenate_lists(&mut items, start),
            Value::Tuple(start) => concatenate_tuples(&mut items, start),
            start => add_numbers(&mut items, start, python),
        }
    }
}

// Join list items onto a copy of `start`. An empty source gives `start`.
fn concatenate_lists(
    items: &mut dyn Iterator<Item = Result<Value>>,
    start: PyList,
) -> Result<Value> {
    let mut total: Option<PyList> = None;
    for item in items {
        let item = item?;
        let Value::List(other) = &item else {
            return Err(raise!(
                TypeError,
                "can only concatenate list (not \"{}\") to list",
                item.type_name()
            ));
        };
        let list = match total {
            Some(list) => list,
            None => PyList::from_source(Source::from(start.clone()))?,
        };
        list.extend(Source::from(other.clone()))?;
        total = Some(list);
    }
    Ok(total.map_or(Value::List(start), Value::List))
}

// Join tuple items onto a copy of `start`. An empty source gives `start`.
fn concatenate_tuples(
    items: &mut dyn Iterator<Item = Result<Value>>,
    start: PyTuple,
) -> Result<Value> {
    let mut total: Option<Vec<Value>> = None;
    for item in items {
        let item = item?;
        let Value::Tuple(other) = &item else {
            return Err(raise!(
                TypeError,
                "can only concatenate tuple (not \"{}\") to tuple",
                item.type_name()
            ));
        };
        total
            .get_or_insert_with(|| start.values().to_vec())
            .extend(other.values().iter().cloned());
    }
    Ok(match total {
        Some(values) => Value::Tuple(PyTuple::new(values)),
        None => Value::Tuple(start),
    })
}

// Add numbers in the stages that CPython runs: small integers, then a
// compensated `float`, then a compensated `complex` from Python 3.14, and
// plain additions for the rest.
fn add_numbers(
    items: &mut dyn Iterator<Item = Result<Value>>,
    start: Value,
    python: Python,
) -> Result<Value> {
    let mut total = start;
    if let Value::Int(n) = &total
        && let Some(n) = n.small()
    {
        match int_stage(items, n)? {
            Step::Done(value) => return Ok(value),
            Step::Other(partial, item) => total = add(partial, item, python)?,
        }
    }
    if python >= Python::V3_12
        && let Value::Float(f) = total
    {
        match float_stage(items, f, python)? {
            Step::Done(value) => return Ok(value),
            Step::Other(partial, item) => total = add(partial, item, python)?,
        }
    }
    if python >= Python::V3_14
        && let Value::Complex(z) = total
    {
        match complex_stage(items, z, python)? {
            Step::Done(value) => return Ok(value),
            Step::Other(partial, item) => total = add(partial, item, python)?,
        }
    }
    for item in items {
        total = add(total, item?, python)?;
    }
    // CPython returns a new float even when no item was added.
    Ok(match total {
        Value::Float(f) => Value::Float(identity::fresh(f)),
        other => other,
    })
}

// Add integers and booleans while the total fits a machine word. CPython
// adds the items after a larger total without compensation.
fn int_stage(items: &mut dyn Iterator<Item = Result<Value>>, start: i64) -> Result<Step> {
    let mut total = start;
    for item in items {
        let item = item?;
        let n = match &item {
            Value::Int(n) => n.small(),
            Value::Bool(b) => Some(i64::from(*b)),
            _ => None,
        };
        let Some(sum) = n.and_then(|n| total.checked_add(n)) else {
            return Ok(Step::Other(Value::Int(total.into()), item));
        };
        total = sum;
    }
    Ok(Step::Done(Value::Int(total.into())))
}

// Add floats with compensation, until another kind of item arrives.
fn float_stage(
    items: &mut dyn Iterator<Item = Result<Value>>,
    total: f64,
    python: Python,
) -> Result<Step> {
    let mut sum = Compensated::new(total);
    for item in items {
        let item = item?;
        if let Value::Float(x) = item {
            sum.add(x);
        } else if !sum.add_integer(&item, python)? {
            return Ok(Step::Other(
                Value::Float(identity::fresh(sum.finish())),
                item,
            ));
        }
    }
    Ok(Step::Done(Value::Float(identity::fresh(sum.finish()))))
}

// Add complex numbers with compensation, until another kind of item arrives.
// A float adds to the real part with compensation.
fn complex_stage(
    items: &mut dyn Iterator<Item = Result<Value>>,
    total: Complex64,
    python: Python,
) -> Result<Step> {
    let (mut real, mut imag) = (Compensated::new(total.re), Compensated::new(total.im));
    for item in items {
        let item = item?;
        if let Value::Complex(z) = item {
            real.add(z.re);
            imag.add(z.im);
        } else if let Value::Float(x) = item {
            real.add(x);
        } else if !real.add_integer(&item, python)? {
            let partial = Complex64::new(real.finish(), imag.finish());
            return Ok(Step::Other(Value::Complex(identity::fresh(partial)), item));
        }
    }
    Ok(Step::Done(Value::Complex(identity::fresh(Complex64::new(
        real.finish(),
        imag.finish(),
    )))))
}

// Add one item to a total with a binary `+`.
fn add(total: Value, item: Value, python: Python) -> Result<Value> {
    if !is_number(&total) || !is_number(&item) {
        return Err(raise!(
            TypeError,
            "unsupported operand type(s) for +: '{}' and '{}'",
            total.type_name(),
            item.type_name()
        ));
    }
    Ok(total
        .number()?
        .binary(Op::Add, item.number()?, python)?
        .into())
}

fn is_number(value: &Value) -> bool {
    matches!(
        value,
        Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Complex(_)
    )
}

#[cfg(test)]
mod tests;
