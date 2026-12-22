//! Binding the keyword arguments of a call with `**` unpacking, with the
//! errors and ordering of `CPython`'s calls.

use std::collections::HashSet;

use crate::{PyDict, Python, Result, RuntimeError, Value, strings, suggestions};

/// How a call can pass a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Only by position.
    PositionalOnly,
    /// By position or by name.
    Positional,
    /// Only by name.
    KeywordOnly,
}

/// A parameter of the called function.
#[derive(Debug, Clone, Copy)]
pub struct Parameter {
    name: &'static str,
    kind: Kind,
    required: bool,
}

impl Parameter {
    /// A parameter named `name`, which `required` says has no default.
    #[must_use]
    pub const fn new(name: &'static str, kind: Kind, required: bool) -> Self {
        Self {
            name,
            kind,
            required,
        }
    }
}

/// The keyword arguments of one call, merged in source order as `CPython`
/// merges them before the call binds them.
#[derive(Debug)]
pub struct Keywords {
    function: &'static str,
    names: HashSet<String>,
    unpacked: Vec<(String, Value)>,
}

impl Keywords {
    /// Start the keywords of a call to `function`, the module-qualified name
    /// that a duplicate keyword's error reports.
    #[must_use]
    pub fn new(function: &'static str) -> Self {
        Self {
            function,
            names: HashSet::new(),
            unpacked: Vec::new(),
        }
    }

    /// Merge a run of keyword arguments that the call names.
    ///
    /// # Errors
    /// Raises a type error when an earlier `**` mapping passed a name.
    pub fn named(&mut self, names: &[&str]) -> Result<()> {
        for name in names {
            self.merge(name)?;
        }
        Ok(())
    }

    /// Merge the entries of a `**` mapping, in its order.
    ///
    /// # Errors
    /// Raises a type error when a key is not a string or the call already
    /// passed it.
    pub fn unpack(&mut self, mapping: &PyDict) -> Result<()> {
        for (key, value) in mapping.pairs() {
            let Value::Str(name) = key else {
                return Err(RuntimeError::new("TypeError: keywords must be strings"));
            };
            self.merge(&name)?;
            self.unpacked.push((name, value));
        }
        Ok(())
    }

    fn merge(&mut self, name: &str) -> Result<()> {
        if self.names.insert(name.to_owned()) {
            Ok(())
        } else {
            Err(RuntimeError::owned(format!(
                "TypeError: {} got multiple values for keyword argument '{name}'",
                self.function
            )))
        }
    }

    /// Bind the unpacked entries to the parameters of the function whose
    /// qualified name is `qualname`, given the parameters that the call
    /// passes by position or by name.
    ///
    /// # Errors
    /// Raises a type error, as `CPython` does, for an entry that names no
    /// parameter or one the call already passed, and for a missing
    /// argument.
    pub fn bind(
        self,
        qualname: &str,
        parameters: &[Parameter],
        given: &[bool],
        python: Python,
    ) -> Result<Bound> {
        let mut values = vec![None; parameters.len()];
        for (name, value) in self.unpacked {
            let found = parameters.iter().position(|parameter| {
                parameter.kind != Kind::PositionalOnly && parameter.name == name
            });
            let Some(index) = found else {
                return Err(unexpected(qualname, &name, parameters, &self.names, python));
            };
            if given[index] {
                return Err(RuntimeError::owned(format!(
                    "TypeError: {qualname}() got multiple values for argument '{name}'"
                )));
            }
            values[index] = Some(value);
        }
        let missing = |keyword_only: bool| -> Vec<String> {
            parameters
                .iter()
                .zip(given)
                .zip(&values)
                .filter(|((parameter, given), value)| {
                    parameter.required
                        && !**given
                        && value.is_none()
                        && (parameter.kind == Kind::KeywordOnly) == keyword_only
                })
                .map(|((parameter, _), _)| strings::repr(parameter.name))
                .collect()
        };
        for (keyword_only, kind) in [(false, "positional"), (true, "keyword-only")] {
            let names = missing(keyword_only);
            if !names.is_empty() {
                return Err(missing_arguments(qualname, kind, &names));
            }
        }
        Ok(Bound(values))
    }
}

// The error for an entry that names no parameter. A positional-only
// parameter that any keyword names takes precedence.
#[cold]
fn unexpected(
    qualname: &str,
    name: &str,
    parameters: &[Parameter],
    names: &HashSet<String>,
    python: Python,
) -> RuntimeError {
    let positional_only: Vec<&str> = parameters
        .iter()
        .filter(|parameter| {
            parameter.kind == Kind::PositionalOnly && names.contains(parameter.name)
        })
        .map(|parameter| parameter.name)
        .collect();
    if !positional_only.is_empty() {
        return RuntimeError::owned(format!(
            "TypeError: {qualname}() got some positional-only arguments passed as keyword arguments: '{}'",
            positional_only.join(", ")
        ));
    }
    let mut message =
        format!("TypeError: {qualname}() got an unexpected keyword argument '{name}'");
    if python >= Python::V3_13 {
        let candidates: Vec<&str> = parameters
            .iter()
            .filter(|parameter| parameter.kind != Kind::PositionalOnly)
            .map(|parameter| parameter.name)
            .collect();
        if let Some(suggestion) = suggestions::closest(name, &candidates) {
            message.extend([". Did you mean '", suggestion, "'?"]);
        }
    }
    RuntimeError::owned(message)
}

#[cold]
fn missing_arguments(qualname: &str, kind: &str, names: &[String]) -> RuntimeError {
    let listed = match names {
        [name] => name.clone(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., second, last] => format!("{}, {second}, and {last}", rest.join(", ")),
        [] => unreachable!("only a missing argument is reported"),
    };
    let plural = if names.len() == 1 { "" } else { "s" };
    RuntimeError::owned(format!(
        "TypeError: {qualname}() missing {} required {kind} argument{plural}: {listed}",
        names.len()
    ))
}

/// The values that a call's `**` mappings bind, one slot per parameter.
#[derive(Debug)]
pub struct Bound(Vec<Option<Value>>);

impl Bound {
    /// Take the value bound to the parameter at `index`, if any.
    pub fn take(&mut self, index: usize) -> Option<Value> {
        self.0[index].take()
    }

    /// Take the value bound to the required parameter at `index`, which
    /// binding has checked the call passes.
    ///
    /// # Panics
    /// Panics if no mapping bound the parameter.
    pub fn required(&mut self, index: usize) -> Value {
        self.take(index)
            .expect("binding reports a missing argument")
    }
}
