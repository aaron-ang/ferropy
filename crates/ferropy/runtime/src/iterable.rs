//! Values that a parameter annotated `Iterable[T]` receives.

use std::rc::Rc;

use crate::{
    Generator, PyBytes, PyDict, PyFrozenSet, PyList, PySet, PyTuple, Range, Result, Source, Value,
    View, strings,
};

/// An iterable that a function receives. Each pass over a container starts
/// again from its first item and sees the container as it is then, while
/// every pass over a generator advances the same items.
#[derive(Clone)]
pub struct Iterable(Kind);

// Set methods treat these containers in their own way, so they stay known.
#[derive(Clone)]
enum Kind {
    Set(PySet),
    FrozenSet(PyFrozenSet),
    Dict(PyDict),
    Other(Rc<dyn Fn() -> Generator>),
}

impl Iterable {
    fn new(iter: impl Fn() -> Generator + 'static) -> Self {
        Self(Kind::Other(Rc::new(iter)))
    }

    /// Iterate over one view of a dict's entries.
    #[must_use]
    pub fn view(dict: PyDict, view: View) -> Self {
        Self::new(move || Generator::new(dict.view(view)))
    }

    /// Start a pass over the items.
    #[must_use]
    pub fn iter(&self) -> Generator {
        match &self.0 {
            Kind::Set(set) => Generator::new(set.clone().into_iter()),
            Kind::FrozenSet(set) => Generator::new(set.clone().into_iter()),
            Kind::Dict(dict) => Generator::new(dict.view(View::Keys)),
            Kind::Other(iter) => iter(),
        }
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
        Self::new(move || generator.clone())
    }
}

impl From<PyList> for Iterable {
    fn from(list: PyList) -> Self {
        Self::new(move || Generator::new(list.clone().into_iter().map(Ok)))
    }
}

impl From<PyTuple> for Iterable {
    fn from(tuple: PyTuple) -> Self {
        Self::new(move || Generator::new(tuple.clone().into_iter().map(Ok)))
    }
}

impl From<String> for Iterable {
    fn from(string: String) -> Self {
        Self::new(move || {
            Generator::new(
                strings::characters(string.clone()).map(|character| Ok(character.into())),
            )
        })
    }
}

impl From<PyBytes> for Iterable {
    fn from(bytes: PyBytes) -> Self {
        Self::new(move || Generator::new(bytes.clone().integers().map(|byte| Ok(byte.into()))))
    }
}

impl From<Range> for Iterable {
    fn from(range: Range) -> Self {
        Self::new(move || Generator::new(range.clone().map(|item| Ok(item.into()))))
    }
}

impl From<PyDict> for Iterable {
    fn from(dict: PyDict) -> Self {
        Self(Kind::Dict(dict))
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
            Kind::Set(set) => Self::Set(set),
            Kind::FrozenSet(set) => Self::FrozenSet(set),
            Kind::Dict(dict) => Self::Dict(dict),
            Kind::Other(_) => Self::Iterable(iterable),
        }
    }
}

#[cfg(test)]
mod tests;
