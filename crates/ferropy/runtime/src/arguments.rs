//! Binding the arguments of a call that unpacks iterables or mappings, with
//! the errors and ordering of `CPython`'s calls.

use std::collections::HashSet;

use crate::{
    Exception, PyDict, PyList, PyTuple, Result, Value, dict::key_of, function::Passed, key::Key,
    raise, strings,
};

/// How a call can pass a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Only by position.
    PositionalOnly,
    /// By position or by name.
    Positional,
    /// Only by name.
    KeywordOnly,
    /// Holds the positional arguments that no other parameter takes, as
    /// `*args` does.
    Variadic,
    /// Holds the keyword arguments that name no other parameter, as
    /// `**kwargs` does.
    Keywords,
}

impl Kind {
    const fn takes_position(self) -> bool {
        matches!(self, Self::PositionalOnly | Self::Positional)
    }

    const fn takes_name(self) -> bool {
        matches!(self, Self::Positional | Self::KeywordOnly)
    }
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

/// The arguments of one call that its source does not match to parameters,
/// merged in source order as `CPython` merges them before the call binds
/// them.
#[derive(Debug)]
pub struct Arguments {
    function: &'static str,
    positional: Vec<Value>,
    names: HashSet<String>,
    keywords: Vec<(String, Value)>,
    // Every key so far, from the first `**` key that is not a string. The
    // call raises for such a key when it starts, after merging the other
    // arguments. Until then, an `__eq__` can match it with any other key.
    merged: Option<PyDict>,
}

impl Arguments {
    /// Start the arguments of a call to `function`, the module-qualified
    /// name that a duplicate keyword's error reports.
    #[must_use]
    pub fn new(function: &'static str) -> Self {
        Self {
            function,
            positional: Vec::new(),
            names: HashSet::new(),
            keywords: Vec::new(),
            merged: None,
        }
    }

    /// The positional arguments so far.
    #[must_use]
    pub fn positional(&self) -> &[Value] {
        &self.positional
    }

    /// Add a positional argument.
    pub fn push(&mut self, value: Value) {
        self.positional.push(value);
    }

    /// Put a positional argument before the others, as the object of a
    /// method call comes first.
    pub fn prepend(&mut self, value: Value) {
        self.positional.insert(0, value);
    }

    /// Call `code` with the arguments as a call passes them, the positional
    /// values and then the keyword values, in the order they were merged.
    ///
    /// # Errors
    /// Raises a type error when a `**` key is not a string, and what `code`
    /// raises.
    pub fn passed<T>(self, code: impl FnOnce(Passed<'_>) -> Result<T>) -> Result<T> {
        self.check_names()?;
        let (names, keyword_values): (Vec<String>, Vec<Value>) = self.keywords.into_iter().unzip();
        let mut values: Vec<Value> = self.positional.into_iter().chain(keyword_values).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        code(Passed::new(&mut values, &names))
    }

    /// Add the items of a starred argument.
    ///
    /// # Errors
    /// Raises a type error for a value that is not iterable.
    pub fn extend(&mut self, iterable: Value) -> Result<()> {
        self.positional.extend(iterable.starred()?);
        Ok(())
    }

    /// Merge a run of keyword arguments that the source matches to
    /// parameters.
    ///
    /// # Errors
    /// Raises a type error when an earlier `**` mapping passed a name.
    pub fn named(&mut self, names: &[&str]) -> Result<()> {
        for name in names {
            self.merge(name)?;
        }
        Ok(())
    }

    /// Merge a keyword argument for the function's `**kwargs`.
    ///
    /// # Errors
    /// Raises a type error when an earlier `**` mapping passed the name.
    pub fn keyword(&mut self, name: &str, value: Value) -> Result<()> {
        self.merge(name)?;
        self.keywords.push((name.to_owned(), value));
        Ok(())
    }

    /// Merge the entries of a `**` mapping, in its order.
    ///
    /// # Errors
    /// Raises a type error when the call already passed a key, what an
    /// `__eq__` raises, and a runtime error if one adds keys to the mapping
    /// or removes them.
    pub fn unpack(&mut self, mapping: &PyDict) -> Result<()> {
        // Like CPython, use the hashes that the dict stores.
        let length = mapping.len();
        for (key, (name, value)) in mapping.hashed_keys().into_iter().zip(mapping.pairs()) {
            if let Value::Str(name) = name {
                self.merge(&name)?;
                self.keywords.push((name, value));
            } else {
                self.merge_other(&key)?.store(key, value)?;
            }
            if mapping.len() != length {
                return Err(raise!(RuntimeError, "dict mutated during update"));
            }
        }
        Ok(())
    }

    /// Merge the entries of a `**` object with a `keys` method. `item` calls
    /// the object's `__getitem__` for each key of `keys`, which can change
    /// meanwhile.
    ///
    /// # Errors
    /// Raises what `item` or an `__eq__` raises, and a type error when the
    /// call already passed a key.
    pub fn unpack_object(
        &mut self,
        keys: PyList,
        item: impl Fn(Value) -> Result<Value>,
    ) -> Result<()> {
        for key in keys {
            if let Value::Str(name) = &key {
                let name = name.clone();
                self.merge(&name)?;
                self.keywords.push((name, item(key)?));
            } else {
                // A repeated key raises before `__getitem__` runs for it.
                let merged = self.merge_other(&key_of(key.clone())?)?;
                let value = item(key.clone())?;
                merged.set(key, value)?;
            }
        }
        Ok(())
    }

    /// The keyword arguments, as `(name, value)` entries of a dict.
    ///
    /// # Errors
    /// Raises a type error when a `**` key is not a string.
    pub fn into_keywords(self) -> Result<impl Iterator<Item = (Value, Value)>> {
        self.check_names()?;
        Ok(self
            .keywords
            .into_iter()
            .map(|(name, value)| (name.into(), value)))
    }

    fn merge(&mut self, name: &str) -> Result<()> {
        let added = match &self.merged {
            None => self.names.insert(name.to_owned()),
            Some(merged) => {
                let key = key_of(Value::Str(name.to_owned()))?;
                let added = !merged.has(&key)?;
                if added {
                    merged.store(key, Value::None)?;
                }
                added
            }
        };
        if added {
            Ok(())
        } else {
            Err(self.repeated(name))
        }
    }

    // Check a `**` key that is not a string. The caller adds it to the merged
    // keys, since a `__getitem__` can run first.
    fn merge_other(&mut self, key: &Key) -> Result<&PyDict> {
        if self.merged.is_none() {
            let names = self.names.drain();
            let pairs = names.map(|name| (Value::Str(name), Value::None)).collect();
            self.merged = Some(PyDict::from_pairs(pairs)?);
        }
        let merged = self.merged.as_ref().expect("the merged keys were just set");
        if merged.has(key)? {
            return Err(self.repeated(&key.value().to_str()?));
        }
        Ok(merged)
    }

    fn check_names(&self) -> Result<()> {
        if self.merged.is_some() {
            return Err(raise!(TypeError, "keywords must be strings"));
        }
        Ok(())
    }

    fn repeated(&self, name: &str) -> Exception {
        raise!(
            TypeError,
            "{} got multiple values for keyword argument '{name}'",
            self.function
        )
    }

    /// Bind the arguments to the parameters of the function whose qualified
    /// name is `qualname`. `given` marks the parameters that the source
    /// passes an argument, the first `leading` of them by position.
    ///
    /// # Errors
    /// Raises a type error, as `CPython` does, for a `**` key that is not a
    /// string, too many positional arguments, for a keyword that names no
    /// parameter or one the call already passed, and for a missing argument.
    pub fn bind(
        self,
        qualname: &str,
        parameters: &[Parameter],
        given: &[bool],
        leading: usize,
    ) -> Result<Bound> {
        self.check_names()?;
        let variadic = |kind| {
            parameters
                .iter()
                .position(|parameter| parameter.kind == kind)
        };
        let multiple = |name: &str| {
            raise!(
                TypeError,
                "{qualname}() got multiple values for argument '{name}'"
            )
        };
        let mut values = vec![None; parameters.len()];
        let positions = parameters
            .iter()
            .filter(|parameter| parameter.kind.takes_position())
            .count();
        let passed = leading + self.positional.len();
        let mut positional = self.positional.into_iter();
        for (index, value) in (leading..positions).zip(positional.by_ref()) {
            if given[index] {
                return Err(multiple(parameters[index].name));
            }
            values[index] = Some(value);
        }
        if let Some(index) = variadic(Kind::Variadic) {
            values[index] = Some(Value::Tuple(PyTuple::new(positional.collect())));
        }
        let mut rest = Vec::new();
        for (name, value) in self.keywords {
            let found = parameters
                .iter()
                .position(|parameter| parameter.kind.takes_name() && parameter.name == name);
            let Some(index) = found else {
                if variadic(Kind::Keywords).is_none() {
                    return Err(unexpected(qualname, &name, parameters, &self.names));
                }
                rest.push((Value::Str(name), value));
                continue;
            };
            if given[index] || values[index].is_some() {
                return Err(multiple(&name));
            }
            values[index] = Some(value);
        }
        if let Some(index) = variadic(Kind::Keywords) {
            values[index] = Some(Value::Dict(PyDict::from_pairs(rest)?));
        }
        if passed > positions && variadic(Kind::Variadic).is_none() {
            return Err(excess_arguments(qualname, positions, passed));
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
) -> Exception {
    let positional_only: Vec<&str> = parameters
        .iter()
        .filter(|parameter| {
            parameter.kind == Kind::PositionalOnly && names.contains(parameter.name)
        })
        .map(|parameter| parameter.name)
        .collect();
    if !positional_only.is_empty() {
        return raise!(
            TypeError,
            "{qualname}() got some positional-only arguments passed as keyword arguments: '{}'",
            positional_only.join(", ")
        );
    }
    raise!(
        TypeError,
        "{qualname}() got an unexpected keyword argument '{name}'"
    )
}

/// The error of a call that passes `passed` positional arguments to
/// `qualname`, which requires exactly `parameters`.
#[cold]
pub(crate) fn mismatched(qualname: &str, parameters: &[&str], passed: usize) -> Exception {
    match parameters.get(passed..) {
        Some(missing) if !missing.is_empty() => {
            let names = missing
                .iter()
                .map(|name| strings::repr(name))
                .collect::<Vec<_>>();
            missing_arguments(qualname, "positional", &names)
        }
        _ => excess_arguments(qualname, parameters.len(), passed),
    }
}

/// The error of a call that passes `passed` positional arguments to
/// `function`, which takes from `least` to `most`.
#[cold]
#[must_use]
pub fn miscounted(function: &str, least: usize, most: usize, passed: usize) -> Exception {
    if passed > most {
        return excess_arguments(function, most, passed);
    }
    let plural = if least == 1 { "" } else { "s" };
    raise!(
        TypeError,
        "{function}() takes at least {least} positional argument{plural} but {passed} given"
    )
}

#[cold]
fn excess_arguments(qualname: &str, positions: usize, passed: usize) -> Exception {
    let plural = if positions == 1 { "" } else { "s" };
    let were = if passed == 1 { "was" } else { "were" };
    raise!(
        TypeError,
        "{qualname}() takes {positions} positional argument{plural} but {passed} {were} given"
    )
}

#[cold]
fn missing_arguments(qualname: &str, kind: &str, names: &[String]) -> Exception {
    let listed = match names {
        [name] => name.clone(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., second, last] => format!("{}, {second}, and {last}", rest.join(", ")),
        [] => unreachable!("only a missing argument is reported"),
    };
    let plural = if names.len() == 1 { "" } else { "s" };
    raise!(
        TypeError,
        "{qualname}() missing {} required {kind} argument{plural}: {listed}",
        names.len()
    )
}

/// The values that the call binds when it runs, one slot per parameter.
#[derive(Debug)]
pub struct Bound(Vec<Option<Value>>);

impl Bound {
    /// Take the value bound to the parameter at `index`, if any.
    pub fn take(&mut self, index: usize) -> Option<Value> {
        self.0[index].take()
    }

    /// Take the positional arguments that the variadic parameter at `index`
    /// holds, in order. A call that binds none gives an empty list.
    pub fn variadic(&mut self, index: usize) -> Vec<Value> {
        match self.take(index) {
            Some(Value::Tuple(tuple)) => tuple.into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// Take the value bound to the required parameter at `index`, which
    /// binding has checked the call passes.
    ///
    /// # Panics
    /// Panics if the call bound no value to the parameter.
    pub fn required(&mut self, index: usize) -> Value {
        self.take(index)
            .expect("binding reports a missing argument")
    }

    /// The values up to the last one that the call binds, with `None` for each
    /// parameter before it that the call leaves out.
    #[must_use]
    pub fn leading(self) -> Vec<Value> {
        let mut values = self.0;
        let count = values.iter().rposition(Option::is_some);
        values.truncate(count.map_or(0, |last| last + 1));
        values.into_iter().map(Option::unwrap_or_default).collect()
    }
}

#[cfg(test)]
mod tests;
