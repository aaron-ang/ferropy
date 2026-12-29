//! Python classes as values, which `isinstance`, `issubclass`, `type` and
//! `is` take.

use std::{
    hash::{Hash, Hasher},
    mem, ptr,
};

use crate::Description;

mod call;

/// A Python class that a value can hold. Two classes are equal only if they
/// are the same class: two program classes with the same name are different.
#[derive(Debug, Clone, Copy)]
pub enum Class {
    /// `NoneType`, the class of `None`.
    NoneType,
    /// `object`, which every class derives from.
    Object,
    /// `type`, the class of classes.
    Type,
    /// `function`, the class of functions.
    Function,
    /// `bool`.
    Bool,
    /// `int`, which `bool` subclasses.
    Int,
    /// `float`.
    Float,
    /// `complex`.
    Complex,
    /// `str`.
    Str,
    /// `bytes`.
    Bytes,
    /// `list`.
    List,
    /// `dict`.
    Dict,
    /// `tuple`.
    Tuple,
    /// `set`.
    Set,
    /// `frozenset`.
    FrozenSet,
    /// A class of the program, or a built-in exception class.
    Program(&'static Description),
}

impl PartialEq for Class {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Program(a), Self::Program(b)) => ptr::eq(*a, *b),
            _ => mem::discriminant(self) == mem::discriminant(other),
        }
    }
}

impl Eq for Class {}

impl Hash for Class {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Program(class) => ptr::from_ref(*class).hash(state),
            _ => mem::discriminant(self).hash(state),
        }
    }
}

impl Class {
    /// The class's name, as its `__name__` gives it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::NoneType => "NoneType",
            Self::Object => "object",
            Self::Type => "type",
            Self::Function => "function",
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Float => "float",
            Self::Complex => "complex",
            Self::Str => "str",
            Self::Bytes => "bytes",
            Self::List => "list",
            Self::Dict => "dict",
            Self::Tuple => "tuple",
            Self::Set => "set",
            Self::FrozenSet => "frozenset",
            Self::Program(class) => class.name,
        }
    }

    /// The name of the module that defines the class. Built-in classes
    /// belong to `builtins`.
    #[must_use]
    pub fn module(self) -> &'static str {
        match self {
            Self::Program(class) => class.module,
            _ => "builtins",
        }
    }

    /// The class as `repr` gives it, such as `<class 'int'>` or
    /// `<class '__main__.A'>`. Built-in classes have no module prefix.
    #[must_use]
    pub fn repr(self) -> String {
        match self.module() {
            "builtins" => format!("<class '{}'>", self.name()),
            module => format!("<class '{module}.{}'>", self.name()),
        }
    }

    /// Report whether the class is a subclass of any of `classes`, as
    /// `issubclass` does. Every class is a subclass of `object`, and `bool`
    /// is a subclass of `int`.
    #[must_use]
    pub fn is_subclass(self, classes: &[Self]) -> bool {
        classes.iter().any(|&class| match (self, class) {
            (Self::Program(a), Self::Program(b)) => a.inherits(b),
            (_, Self::Object) | (Self::Bool, Self::Int) => true,
            _ => self == class,
        })
    }
}

#[cfg(test)]
mod tests;
