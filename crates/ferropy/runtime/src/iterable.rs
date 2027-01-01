//! Values that a parameter annotated `Iterable[T]` receives.

use std::{iter, rc::Rc};

use crate::{
    Generator, PyBytes, PyDict, PyDictView, PyFrozenSet, PyList, PyRange, PySet, PyTuple, Range,
    Result, Source, Value, View, object::iterate, strings,
};

/// An iterable that a function receives. Each pass over a container starts
/// again from its first item and sees the container as it is then, while
/// every pass over a generator advances the same items.
#[derive(Clone)]
pub struct Iterable(Kind);

// Set methods, `extend` and `tuple()` treat these containers in their own
// way, so they stay known. A list stays known too, so that `extend` takes a
// snapshot of it.
#[derive(Clone)]
enum Kind {
    List(PyList),
    Set(PySet),
    FrozenSet(PyFrozenSet),
    Dict(PyDict),
    Tuple(PyTuple),
    Other(Rc<dyn Fn() -> Result<Generator>>),
}

impl Iterable {
    fn new(iter: impl Fn() -> Generator + 'static) -> Self {
        Self::fallible(move || Ok(iter()))
    }

    fn fallible(iter: impl Fn() -> Result<Generator> + 'static) -> Self {
        Self(Kind::Other(Rc::new(iter)))
    }

    /// Iterate over an object or another value, which starts a pass with
    /// `__iter__` each time, as [`iterate`] does. A list, tuple, set, frozenset
    /// or dict keeps its own kind.
    #[must_use]
    pub fn object(value: Value) -> Self {
        match value {
            Value::List(list) => list.into(),
            Value::Tuple(tuple) => tuple.into(),
            Value::Set(set) => set.into(),
            Value::FrozenSet(set) => set.into(),
            Value::Dict(dict) => dict.into(),
            Value::DictView(view) => view.into(),
            value => Self::fallible(move || iterate(value.clone())),
        }
    }

    /// Iterate over one view of a dict's entries.
    #[must_use]
    pub fn view(dict: PyDict, view: View) -> Self {
        Self::new(move || Generator::container(view.iterator(), dict.view(view)))
    }

    /// Start a pass over the items. An error of an object's `__iter__` is the
    /// only item of the pass.
    #[must_use]
    pub fn iter(&self) -> Generator {
        self.start()
            .unwrap_or_else(|error| Generator::new(&"iterator", iter::once(Err(error))))
    }

    /// Start a pass over the items, as the built-in `iter` does.
    ///
    /// # Errors
    ///
    /// Raises what an object's `__iter__` raises.
    pub fn start(&self) -> Result<Generator> {
        Ok(match &self.0 {
            Kind::List(list) => Generator::new(&"list_iterator", list.clone().into_iter().map(Ok)),
            Kind::Set(set) => Generator::container(&"set_iterator", set.clone().into_iter()),
            Kind::FrozenSet(set) => Generator::container(&"set_iterator", set.clone().into_iter()),
            Kind::Dict(dict) => Generator::container(View::Keys.iterator(), dict.view(View::Keys)),
            Kind::Tuple(tuple) => {
                Generator::new(&"tuple_iterator", tuple.clone().into_iter().map(Ok))
            }
            Kind::Other(iter) => return iter(),
        })
    }
}

impl IntoIterator for &Iterable {
    type Item = Result<Value>;
    type IntoIter = Generator;

    fn into_iter(self) -> Generator {
        self.iter()
    }
}

impl From<Generator> for Iterable {
    fn from(generator: Generator) -> Self {
        Self::fallible(move || generator.restart())
    }
}

impl From<PyList> for Iterable {
    fn from(list: PyList) -> Self {
        Self(Kind::List(list))
    }
}

impl From<PyTuple> for Iterable {
    fn from(tuple: PyTuple) -> Self {
        Self(Kind::Tuple(tuple))
    }
}

impl From<String> for Iterable {
    fn from(string: String) -> Self {
        Self::new(move || {
            Generator::new(
                &"str_iterator",
                strings::characters(string.clone()).map(|character| Ok(character.into())),
            )
        })
    }
}

impl From<PyBytes> for Iterable {
    fn from(bytes: PyBytes) -> Self {
        Self::new(move || {
            Generator::new(
                &"bytes_iterator",
                bytes.clone().integers().map(|byte| Ok(byte.into())),
            )
        })
    }
}

impl From<Range> for Iterable {
    fn from(range: Range) -> Self {
        Self::new(move || {
            Generator::new(&"range_iterator", range.clone().map(|item| Ok(item.into())))
        })
    }
}

impl From<PyRange> for Iterable {
    fn from(range: PyRange) -> Self {
        Self::new(move || {
            Generator::new(&"range_iterator", range.iter().map(|item| Ok(item.into())))
        })
    }
}

impl From<PyDict> for Iterable {
    fn from(dict: PyDict) -> Self {
        Self(Kind::Dict(dict))
    }
}

impl From<PyDictView> for Iterable {
    fn from(view: PyDictView) -> Self {
        Self::view(view.dict().clone(), view.kind())
    }
}

impl From<PySet> for Iterable {
    fn from(set: PySet) -> Self {
        Self(Kind::Set(set))
    }
}

impl From<PyFrozenSet> for Iterable {
    fn from(set: PyFrozenSet) -> Self {
        Self(Kind::FrozenSet(set))
    }
}

impl From<Iterable> for Source {
    fn from(iterable: Iterable) -> Self {
        match iterable.0 {
            Kind::List(list) => Self::List(list),
            Kind::Set(set) => Self::Set(set),
            Kind::FrozenSet(set) => Self::FrozenSet(set),
            Kind::Dict(dict) => Self::Dict(dict),
            Kind::Tuple(tuple) => Self::Tuple(tuple),
            Kind::Other(_) => Self::Iterable(iterable),
        }
    }
}

#[cfg(test)]
mod tests;
