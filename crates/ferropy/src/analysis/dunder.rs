//! The special methods that the emitter and the runtime handle by name.

use strum::{Display, EnumIter, EnumString, IntoStaticStr};

/// A special method that the program can define.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display, EnumString, EnumIter, IntoStaticStr)]
pub(crate) enum Dunder {
    #[strum(serialize = "__init__")]
    Init,
    #[strum(serialize = "__del__")]
    Del,
    #[strum(serialize = "__repr__")]
    Repr,
    #[strum(serialize = "__str__")]
    Str,
    #[strum(serialize = "__eq__")]
    Eq,
    #[strum(serialize = "__hash__")]
    Hash,
}

impl Dunder {
    /// Report whether the method converts an object to text.
    pub(crate) fn converts_to_text(self) -> bool {
        match self {
            Self::Repr | Self::Str => true,
            Self::Init | Self::Del | Self::Eq | Self::Hash => false,
        }
    }

    /// Report whether the runtime calls the method on an object.
    pub(crate) fn called_by_runtime(self) -> bool {
        match self {
            Self::Del | Self::Repr | Self::Str | Self::Eq | Self::Hash => true,
            Self::Init => false,
        }
    }

    /// The number of positional parameters that Python passes to the method,
    /// or `None` when the call site decides.
    pub(crate) fn positional_parameters(self) -> Option<usize> {
        match self {
            Self::Eq => Some(2),
            Self::Del | Self::Repr | Self::Str | Self::Hash => Some(1),
            Self::Init => None,
        }
    }
}
