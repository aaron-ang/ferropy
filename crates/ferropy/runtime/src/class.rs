//! Python classes as values, which `isinstance`, `issubclass`, `type` and
//! `is` take.

use std::{
    cell::RefCell,
    hash::{Hash, Hasher},
    mem, ptr,
};

use crate::{Description, ExceptionKind, PyTuple, Result, Value, raise};

mod call;

thread_local! {
    static CREATING: RefCell<Vec<Class>> = const { RefCell::new(Vec::new()) };
}

struct CreatingGuard;

impl Drop for CreatingGuard {
    fn drop(&mut self) {
        CREATING.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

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
    /// `enum.EnumType`, the class of enumerations.
    EnumType,
    /// `function`, the class of functions written in Python.
    Function,
    /// `builtin_function_or_method`, the class of builtins such as `abs`.
    BuiltinFunction,
    /// `method`, the class of a function bound to an object.
    Method,
    /// `coroutine`, the class of what a call of an `async` function gives.
    Coroutine,
    /// `async_generator`, the class of what a call of an `async` function that
    /// yields gives.
    AsyncGenerator,
    /// `generator`, the class of what a call of a function that yields gives.
    Generator,
    /// The class of a built-in iterator, such as `zip` or `list_iterator`. The
    /// reference to its name keeps a class at two words.
    Iterator(&'static &'static str),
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
    /// `weakref.ReferenceType` (`weakref.ref`).
    WeakRef,
    /// `slice`.
    Slice,
    /// `range`.
    Range,
    /// `dict_keys`.
    DictKeys,
    /// `dict_values`.
    DictValues,
    /// `dict_items`.
    DictItems,
    /// A class of the program, or a built-in exception class.
    Program(&'static Description),
}

impl PartialEq for Class {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Program(a), Self::Program(b)) => ptr::eq(*a, *b),
            (Self::Iterator(a), Self::Iterator(b)) => a == b,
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
    /// Run `call`, which calls the `__set_name__` of a value in a class body.
    ///
    /// # Errors
    /// Raises `RuntimeError` with `message` from any exception of the call, as
    /// Python did before 3.12.
    pub fn name_attribute(message: &'static str, call: impl FnOnce() -> Result<()>) -> Result<()> {
        call().map_err(|error| raise!(RuntimeError, "{message}").caused_by(Some(error)))
    }

    /// Run `body` while `self` is the class being constructed by a metaclass's
    /// `__new__`, so `type.__new__` (`super().__new__`) returns `self`.
    ///
    /// # Errors
    ///
    /// Propagates any exception raised by `body`.
    pub fn creating_class<T>(self, body: impl FnOnce() -> Result<T>) -> Result<T> {
        CREATING.with(|stack| stack.borrow_mut().push(self));
        let _guard = CreatingGuard;
        body()
    }

    /// Return the class currently being created by a metaclass `__new__`, as
    /// `type.__new__` (`super().__new__`) returns it.
    ///
    /// # Errors
    ///
    /// Raises `TypeError` if called outside metaclass class creation.
    pub fn creating() -> Result<Self> {
        CREATING
            .with(|stack| stack.borrow().last().copied())
            .ok_or_else(|| {
                raise!(
                    TypeError,
                    "dynamic class creation with `type.__new__` is not supported"
                )
            })
    }

    /// The class's name, as its `__name__` gives it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::NoneType => "NoneType",
            Self::Object => "object",
            Self::Type => "type",
            Self::EnumType => "EnumType",
            Self::Function => "function",
            Self::BuiltinFunction => "builtin_function_or_method",
            Self::Method => "method",
            Self::Coroutine => "coroutine",
            Self::AsyncGenerator => "async_generator",
            Self::Generator => "generator",
            Self::Iterator(name) => name,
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
            Self::WeakRef => "ReferenceType",
            Self::Slice => "slice",
            Self::Range => "range",
            Self::DictKeys => "dict_keys",
            Self::DictValues => "dict_values",
            Self::DictItems => "dict_items",
            Self::Program(class) => class.name,
        }
    }

    /// The name of the module that defines the class. Built-in classes
    /// belong to `builtins`.
    #[must_use]
    pub fn module(self) -> &'static str {
        match self {
            Self::Program(class) => class.module,
            Self::EnumType => "enum",
            Self::WeakRef => "weakref",
            _ => "builtins",
        }
    }

    /// The class of the class, as `type` gives it.
    #[must_use]
    pub(crate) fn class_of(self) -> Self {
        match self {
            Self::Program(class) if let Some(meta) = class.metaclass => Self::Program(meta),
            Self::Program(class) if class.members.is_some() => Self::EnumType,
            _ => Self::Type,
        }
    }

    /// The class as `repr` gives it, such as `<class 'int'>` or
    /// `<class '__main__.A'>`. Built-in classes have no module prefix. The
    /// class of an enumeration is `<enum 'A'>`.
    #[must_use]
    pub fn repr(self) -> String {
        if let Self::Program(Description {
            name,
            members: Some(_),
            ..
        }) = self
        {
            return format!("<enum '{name}'>");
        }
        match self.module() {
            "builtins" => format!("<class '{}'>", self.name()),
            module => format!("<class '{module}.{}'>", self.name()),
        }
    }

    /// The members of the class of an enumeration, which contains them.
    pub(crate) fn members(self) -> Option<PyTuple> {
        match self {
            Self::Program(class) => class.members.map(|members| members()),
            _ => None,
        }
    }

    /// Report whether the class is a subclass of any of `classes`, as
    /// `issubclass` does. Every class is a subclass of `object`, `bool` is one
    /// of `int`, `EnumType` is one of `type`, and program metaclasses subclass
    /// `type`.
    #[must_use]
    pub fn is_subclass(self, classes: &[Self]) -> bool {
        classes.iter().any(|&class| match (self, class) {
            (Self::Program(a), Self::Program(b)) => a.inherits(b),
            (Self::Program(a), Self::Type) if a.is_metaclass => true,
            (_, Self::Object) | (Self::Bool, Self::Int) | (Self::EnumType, Self::Type) => true,
            _ => self == class,
        })
    }

    /// Report whether the class is a subclass of `classes`, a class or a
    /// tuple of classes and such tuples, as `issubclass` does.
    ///
    /// # Errors
    ///
    /// Raises a type error on reaching any other value.
    pub fn is_subclass_of(self, classes: &Value) -> Result<bool> {
        match classes {
            Value::Class(class) => Ok(self.is_subclass(&[*class])),
            Value::Tuple(items) => {
                for item in items.values() {
                    if self.is_subclass_of(item)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            _ => Err(raise!(
                TypeError,
                "a class test needs a class or a tuple of classes"
            )),
        }
    }

    /// The exception classes that an `except` clause, or the method of an
    /// exception group, matches for `classes`, a class or a tuple of classes.
    ///
    /// # Errors
    ///
    /// Raises a type error for a value that is not an exception class.
    pub fn matched(classes: &Value) -> Result<Vec<&'static Description>> {
        let class = |class: &Value| match class {
            Value::Class(Self::Program(class))
                if class.inherits(ExceptionKind::BaseException.class()) =>
            {
                Ok(*class)
            }
            _ => Err(raise!(
                TypeError,
                "catching a value that is not an exception class"
            )),
        };
        match classes {
            Value::Tuple(items) => items.values().iter().map(class).collect(),
            other => Ok(vec![class(other)?]),
        }
    }

    /// The exception classes that an `except*` clause matches for `classes`.
    ///
    /// # Errors
    ///
    /// Raises a type error for a value that is not an exception class, or
    /// that is a class of exception groups.
    pub fn matched_in_group(classes: &Value) -> Result<Vec<&'static Description>> {
        let matched = Self::matched(classes)?;
        let group = ExceptionKind::BaseExceptionGroup.class();
        if matched.iter().any(|class| class.inherits(group)) {
            return Err(raise!(
                TypeError,
                "catching an exception group with `except*`"
            ));
        }
        Ok(matched)
    }
}

#[cfg(test)]
mod tests;
