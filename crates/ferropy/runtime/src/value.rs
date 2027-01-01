//! Tagged Python values stored in containers.

use std::{array, mem};

use crate::object::{class_of, no_index, no_item, no_length, object_items, search};
use crate::{
    AnyObject, AsyncGenerator, Class, Complex64, Coroutine, Exception, Function, Generator, Handle,
    Iterable, PyBytes, PyDict, PyDictView, PyFrozenSet, PyInt, PyList, PyNumber, PyRange, PySet,
    PySlice, PyTuple, Python, Result, Truth, View, WeakRef, asyncio::Future, compare, error,
    format, hash, raise, repr, strings,
};

/// A Python value whose kind is checked when it leaves a container.
#[derive(Debug, Clone, Default)]
pub enum Value {
    /// `None`.
    #[default]
    None,
    /// `bool`.
    Bool(bool),
    /// `int`.
    Int(PyInt),
    /// `float`.
    Float(f64),
    /// `complex`.
    Complex(Complex64),
    /// `str`.
    Str(String),
    /// An immutable `bytes`.
    Bytes(PyBytes),
    /// A shared `list`.
    List(PyList),
    /// A shared `dict`.
    Dict(PyDict),
    /// An immutable `tuple`.
    Tuple(PyTuple),
    /// A shared `set`.
    Set(PySet),
    /// An immutable `frozenset`.
    FrozenSet(PyFrozenSet),
    /// A `slice` object.
    Slice(PySlice),
    /// An immutable `range`.
    Range(PyRange),
    /// A live view of a `dict` (`dict_keys`, `dict_values`, or `dict_items`).
    DictView(PyDictView),
    /// An instance of one of the program's classes.
    Object(AnyObject),
    /// A function.
    Function(Function),
    /// A class.
    Class(Class),
    /// A coroutine that the program holds.
    Coroutine(Coroutine),
    /// An asynchronous generator.
    AsyncGenerator(AsyncGenerator),
    /// A task or another future.
    Future(Future),
    /// A generator or a built-in iterator that the program holds.
    Generator(Generator),
    /// A weak reference (`weakref.ref`).
    WeakRef(WeakRef),
}

macro_rules! conversion {
    ($type:ty, $variant:ident) => {
        impl From<$type> for Value {
            fn from(value: $type) -> Self {
                Self::$variant(value)
            }
        }
    };
}
conversion!(bool, Bool);
conversion!(PyInt, Int);
conversion!(f64, Float);
conversion!(Complex64, Complex);
conversion!(String, Str);
conversion!(PyBytes, Bytes);
conversion!(PyList, List);
conversion!(PyDict, Dict);
conversion!(PyTuple, Tuple);
conversion!(PySlice, Slice);
conversion!(PyRange, Range);
conversion!(PyDictView, DictView);
conversion!(Class, Class);
conversion!(Coroutine, Coroutine);
conversion!(AsyncGenerator, AsyncGenerator);
conversion!(Future, Future);
conversion!(WeakRef, WeakRef);

// A function that calls a class is that class, and one that calls an object
// is that object.
impl From<Function> for Value {
    fn from(function: Function) -> Self {
        if let Some(class) = function.class() {
            Self::Class(class)
        } else if let Some(object) = function.held_object() {
            Self::Object(object)
        } else {
            Self::Function(function)
        }
    }
}

impl From<()> for Value {
    fn from((): ()) -> Self {
        Self::None
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::None, Into::into)
    }
}

impl From<PyNumber> for Value {
    fn from(value: PyNumber) -> Self {
        match value {
            PyNumber::Bool(b) => Self::Bool(b),
            PyNumber::Int(n) => Self::Int(n),
            PyNumber::Float(f) => Self::Float(f),
            PyNumber::Complex(z) => Self::Complex(z),
        }
    }
}

macro_rules! unbox {
    ($(#[$doc:meta])* $name:ident, $type:ty, $expected:literal, $variant:ident) => {
        $(#[$doc])*
        ///
        /// # Errors
        /// Raises a type error for any other kind.
        pub fn $name(self) -> Result<$type> {
            match self {
                Self::$variant(value) => Ok(value),
                other => Err(other.mismatch($expected)),
            }
        }
    };
}

impl Value {
    /// The Python type name, as `type(value).__name__` reports it.
    #[must_use]
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::None => "NoneType",
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::Complex(_) => "complex",
            Self::Str(_) => "str",
            Self::Bytes(_) => "bytes",
            Self::List(_) => "list",
            Self::Dict(_) => "dict",
            Self::Tuple(_) => "tuple",
            Self::Set(_) => "set",
            Self::FrozenSet(_) => "frozenset",
            Self::Slice(_) => "slice",
            Self::Range(_) => "range",
            Self::DictView(view) => view.type_name(),
            Self::Object(object) => object.class().name,
            Self::Function(function) => function.class_of().name(),
            Self::Class(class) => class.class_of().name(),
            Self::Coroutine(_) => "coroutine",
            Self::AsyncGenerator(_) => "async_generator",
            Self::Future(future) => future.class_of().name(),
            Self::Generator(generator) => generator.class().name(),
            Self::WeakRef(_) => "ReferenceType",
        }
    }

    /// The class of the value, as `type(value)` gives it. The class of a
    /// class is `type`, or `EnumType` for an enumeration.
    #[must_use]
    pub fn class_of(&self) -> Class {
        match self {
            Self::None => Class::NoneType,
            Self::Bool(_) => Class::Bool,
            Self::Int(_) => Class::Int,
            Self::Float(_) => Class::Float,
            Self::Complex(_) => Class::Complex,
            Self::Str(_) => Class::Str,
            Self::Bytes(_) => Class::Bytes,
            Self::List(_) => Class::List,
            Self::Dict(_) => Class::Dict,
            Self::Tuple(_) => Class::Tuple,
            Self::Set(_) => Class::Set,
            Self::FrozenSet(_) => Class::FrozenSet,
            Self::Slice(_) => Class::Slice,
            Self::Range(_) => Class::Range,
            Self::DictView(view) => match view.kind() {
                View::Keys => Class::DictKeys,
                View::Values => Class::DictValues,
                View::Items => Class::DictItems,
            },
            Self::Object(object) => class_of(object),
            Self::Function(function) => function.class_of(),
            Self::Class(class) => class.class_of(),
            Self::Coroutine(_) => Class::Coroutine,
            Self::AsyncGenerator(_) => Class::AsyncGenerator,
            Self::Future(future) => future.class_of(),
            Self::Generator(generator) => generator.class(),
            Self::WeakRef(_) => Class::WeakRef,
        }
    }

    // ty proved the kind statically, so a mismatch indicates a compiler bug.
    pub(crate) fn mismatch(&self, expected: &str) -> Exception {
        raise!(TypeError, "expected {expected}, got {}", self.type_name())
    }

    #[inline]
    pub(crate) fn as_number(&self) -> Option<PyNumber> {
        match self {
            Self::Bool(b) => Some(PyNumber::Bool(*b)),
            Self::Int(n) => Some(PyNumber::Int(n.clone())),
            Self::Float(f) => Some(PyNumber::Float(*f)),
            Self::Complex(z) => Some(PyNumber::Complex(*z)),
            Self::None
            | Self::Str(_)
            | Self::Bytes(_)
            | Self::List(_)
            | Self::Dict(_)
            | Self::Tuple(_)
            | Self::Set(_)
            | Self::FrozenSet(_)
            | Self::Slice(_)
            | Self::Range(_)
            | Self::DictView(_)
            | Self::Object(_)
            | Self::Function(_)
            | Self::Class(_)
            | Self::Coroutine(_)
            | Self::Generator(_)
            | Self::AsyncGenerator(_)
            | Self::Future(_)
            | Self::WeakRef(_) => None,
        }
    }

    /// Unbox a number, keeping its Python kind.
    ///
    /// # Errors
    /// Raises a type error for any other kind.
    #[inline]
    pub fn number(self) -> Result<PyNumber> {
        match self {
            Self::Bool(b) => Ok(PyNumber::Bool(b)),
            Self::Int(n) => Ok(PyNumber::Int(n)),
            Self::Float(f) => Ok(PyNumber::Float(f)),
            Self::Complex(z) => Ok(PyNumber::Complex(z)),
            other @ (Self::None
            | Self::Str(_)
            | Self::Bytes(_)
            | Self::List(_)
            | Self::Dict(_)
            | Self::Tuple(_)
            | Self::Set(_)
            | Self::FrozenSet(_)
            | Self::Slice(_)
            | Self::Range(_)
            | Self::DictView(_)
            | Self::Object(_)
            | Self::Function(_)
            | Self::Class(_)
            | Self::Coroutine(_)
            | Self::Generator(_)
            | Self::AsyncGenerator(_)
            | Self::Future(_)
            | Self::WeakRef(_)) => Err(other.mismatch("a number")),
        }
    }

    /// Unbox an `int` or a `bool`, keeping its Python kind.
    ///
    /// # Errors
    /// Raises a type error for any other kind.
    #[inline]
    pub fn integral(self) -> Result<PyNumber> {
        match self {
            Self::Bool(b) => Ok(PyNumber::Bool(b)),
            Self::Int(n) => Ok(PyNumber::Int(n)),
            other => Err(other.mismatch("int")),
        }
    }

    /// Unbox a `float`, or an `int` or a `bool` that stands for one, keeping its
    /// Python kind.
    ///
    /// # Errors
    /// Raises a type error for any other kind.
    #[inline]
    pub fn real(self) -> Result<PyNumber> {
        match self {
            Self::Bool(b) => Ok(PyNumber::Bool(b)),
            Self::Int(n) => Ok(PyNumber::Int(n)),
            Self::Float(f) => Ok(PyNumber::Float(f)),
            other => Err(other.mismatch("float")),
        }
    }

    /// Convert an `int`, or an object with its `__index__`, to the integer that
    /// an index, a bound or a count takes.
    ///
    /// # Errors
    /// Raises what `__index__` raises, and a type error for any other kind.
    pub fn index(&self) -> Result<PyInt> {
        match self {
            Self::Bool(b) => Ok(PyInt::from(i64::from(*b))),
            Self::Int(n) => Ok(n.clone()),
            Self::Object(object) => match object.index()? {
                Some(index) => Ok(index),
                None => no_index(self.type_name()),
            },
            other => no_index(other.type_name()),
        }
    }

    /// Convert an argument that turns an option on unless it is zero, as
    /// `CPython` 3.11 converts one.
    ///
    /// # Errors
    /// Raises what [`index`](Self::index) raises, and an overflow error for an
    /// integer outside the range of a C `int`.
    pub fn switch(&self) -> Result<bool> {
        Ok(self.index()?.c_int()? != 0)
    }

    /// Convert a bound as [`index`](Self::index) does, where `None` leaves the
    /// bound open.
    ///
    /// # Errors
    /// Raises what `index` raises.
    pub fn optional_index(&self) -> Result<Option<PyInt>> {
        match self {
            Self::None => Ok(None),
            bound => bound.index().map(Some),
        }
    }

    /// Copy a number out, keeping its Python kind.
    ///
    /// # Errors
    /// Raises a type error for any other kind.
    #[inline]
    pub fn to_number(&self) -> Result<PyNumber> {
        self.as_number().ok_or_else(|| self.mismatch("a number"))
    }

    unbox!(
        /// Unbox a `bool`.
        boolean,
        bool,
        "bool",
        Bool
    );
    unbox!(
        /// Unbox a `str`.
        string,
        String,
        "str",
        Str
    );
    unbox!(
        /// Unbox a `bytes`.
        bytes,
        PyBytes,
        "bytes",
        Bytes
    );
    unbox!(
        /// Unbox a `slice`.
        slice,
        PySlice,
        "slice",
        Slice
    );
    unbox!(
        /// Unbox a `list` handle.
        list,
        PyList,
        "list",
        List
    );
    unbox!(
        /// Unbox a `dict` handle.
        dict,
        PyDict,
        "dict",
        Dict
    );
    unbox!(
        /// Unbox a `tuple`.
        tuple,
        PyTuple,
        "tuple",
        Tuple
    );
    unbox!(
        /// Unbox a `set` handle.
        set,
        PySet,
        "set",
        Set
    );
    unbox!(
        /// Unbox a `frozenset`.
        frozenset,
        PyFrozenSet,
        "frozenset",
        FrozenSet
    );
    unbox!(
        /// Unbox a `range`.
        range,
        PyRange,
        "range",
        Range
    );
    unbox!(
        /// Unbox a dict view.
        dict_view,
        PyDictView,
        "dict view",
        DictView
    );
    unbox!(
        /// Unbox a coroutine.
        coroutine,
        Coroutine,
        "coroutine",
        Coroutine
    );
    unbox!(
        /// Unbox an asynchronous generator.
        async_generator,
        AsyncGenerator,
        "async generator",
        AsyncGenerator
    );
    unbox!(
        /// Unbox a task or another future.
        future,
        Future,
        "future",
        Future
    );
    unbox!(
        /// Unbox a weak reference.
        weakref,
        WeakRef,
        "weakref",
        WeakRef
    );
    /// Unbox an iterator. An object becomes the iterator that calls its
    /// `__next__`.
    ///
    /// # Errors
    /// Raises a type error for any other value.
    pub fn generator(self) -> Result<Generator> {
        match self {
            Self::Generator(generator) => Ok(generator),
            Self::Object(object) => Ok(Generator::stepping(object)),
            other => Err(other.mismatch("an iterator")),
        }
    }

    /// Unbox a function. A class becomes the function that calls it, and an
    /// object becomes the function that calls its `__call__`.
    ///
    /// # Errors
    /// Raises a type error for any other kind, and for an object whose class
    /// has no `__call__`.
    pub fn function(self) -> Result<Function> {
        match self {
            Self::Function(function) => Ok(function),
            Self::Class(class) => Ok(class.into()),
            Self::WeakRef(weak) => Ok(weak.as_function()),
            Self::Object(object) => match object.callable() {
                Some(function) => Ok(function),
                None => Err(Self::Object(object).mismatch("a function")),
            },
            other => Err(other.mismatch("a function")),
        }
    }

    /// Report whether code can call the value.
    #[must_use]
    pub fn callable(&self) -> bool {
        match self {
            Self::Function(_) | Self::Class(_) | Self::WeakRef(_) => true,
            Self::Object(object) => object.callable().is_some(),
            _ => false,
        }
    }

    unbox!(
        /// Unbox a class.
        class,
        Class,
        "a class",
        Class
    );

    /// Unbox an instance of the class whose handle `T` is.
    ///
    /// # Errors
    /// Raises a type error for any other value.
    pub fn object<T: Handle>(self) -> Result<T> {
        let object = match &self {
            Self::Object(object) => T::downcast(object),
            _ => None,
        };
        object.ok_or_else(|| self.mismatch(T::CLASS.name))
    }

    /// The object as an instance of the class whose handle `T` is, or `None`
    /// for any other value.
    #[must_use]
    pub fn downcast<T: Handle>(&self) -> Option<T> {
        match self {
            Self::Object(object) => T::downcast(object),
            _ => None,
        }
    }

    /// Unbox an exception.
    ///
    /// # Errors
    /// Raises a type error for any other value.
    pub fn exception(self) -> Result<Exception> {
        self.try_into()
    }

    /// The exception that the value is, or that it makes if it is a class.
    ///
    /// # Errors
    /// Raises what the class raises, and a type error for a value or an instance
    /// that is not an exception.
    pub fn instance(self) -> Result<Exception> {
        match self {
            Self::Class(class) => class.call(&mut [])?.exception(),
            other => other.exception(),
        }
    }

    /// The exception that a `raise` of the value raises, which is the
    /// [`instance`](Self::instance) with a new mark if it is a group.
    ///
    /// # Errors
    /// Raises what `instance` raises.
    pub fn raised(self) -> Result<Exception> {
        self.instance().map(Exception::raised_anew)
    }

    /// Unbox a value that may be `None`, unboxing anything else with `unbox`.
    ///
    /// # Errors
    /// Raises the type error that `unbox` raises.
    pub fn optional<T>(self, unbox: impl FnOnce(Self) -> Result<T>) -> Result<Option<T>> {
        match self {
            Self::None => Ok(None),
            other => unbox(other).map(Some),
        }
    }

    /// Report whether both values are the same object of the program's
    /// classes, the same coroutine or iterator, both `None`, or equal classes, as
    /// `is` does when one operand can only be one of these.
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::None, Self::None) => true,
            (Self::Object(a), Self::Object(b)) => a.id() == b.id(),
            (Self::Class(a), Self::Class(b)) => a == b,
            (Self::Coroutine(a), Self::Coroutine(b)) => a == b,
            (Self::AsyncGenerator(a), Self::AsyncGenerator(b)) => a == b,
            (Self::Future(a), Self::Future(b)) => a == b,
            (Self::Generator(a), Self::Generator(b)) => a == b,
            (Self::WeakRef(a), Self::WeakRef(b)) => a.ptr_eq(b),
            _ => false,
        }
    }

    /// Report whether the value is `None`, as `value is None` does.
    #[must_use]
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Test truthiness as Python's `bool` does: `None`, zero and empty
    /// containers are false. An object is true here; use `TryTruth` to call
    /// its `__bool__` or `__len__`.
    #[must_use]
    pub fn truth(&self) -> bool {
        Truth::truth(self)
    }

    /// Return the value if it is an instance of any of `classes`, those that
    /// its annotation admits.
    ///
    /// # Errors
    /// Raises a type error for an instance of any other class.
    #[inline]
    pub fn admitted(self, classes: &[Class]) -> Result<Self> {
        if self.is_instance(classes) {
            return Ok(self);
        }
        Err(self.mismatch("a value that the annotation admits"))
    }

    /// Report whether the value is an instance of any of `classes`, as
    /// `isinstance` does. A `bool` is also an `int`.
    #[inline]
    #[must_use]
    pub fn is_instance(&self, classes: &[Class]) -> bool {
        self.class_of().is_subclass(classes)
    }

    /// Report whether the value is an instance of `classes`, a class or a
    /// tuple of classes and such tuples, as `isinstance` does.
    ///
    /// # Errors
    /// Raises a type error on reaching any other value.
    pub fn is_instance_of(&self, classes: &Self) -> Result<bool> {
        self.class_of().is_subclass_of(classes)
    }

    /// Unbox `None`.
    ///
    /// # Errors
    /// Raises a type error for any other kind.
    pub fn unit(self) -> Result<()> {
        match self {
            Self::None => Ok(()),
            other => Err(other.mismatch("None")),
        }
    }

    /// Unbox a string or container as the iterable a parameter receives.
    ///
    /// # Errors
    /// Raises a type error for any other kind.
    pub fn iterable(self) -> Result<Iterable> {
        Ok(match self {
            Self::Str(value) => value.into(),
            Self::Bytes(value) => value.into(),
            Self::List(list) => list.into(),
            Self::Dict(dict) => dict.into(),
            Self::Tuple(tuple) => tuple.into(),
            Self::Set(set) => set.into(),
            Self::FrozenSet(set) => set.into(),
            Self::Range(range) => range.into(),
            Self::Object(object) => Iterable::object(Self::Object(object)),
            Self::Generator(generator) => generator.into(),
            Self::Class(class) if let Some(members) = class.members() => members.into(),
            other => return Err(other.mismatch("an iterable")),
        })
    }

    /// The length of a string or container, as `len` returns it.
    ///
    /// # Errors
    /// Raises a type error for any other kind.
    pub fn length(&self) -> Result<PyInt> {
        match self {
            Self::Str(value) => Ok(strings::length(value)),
            Self::Bytes(value) => Ok(value.length()),
            Self::List(list) => Ok(list.length()),
            Self::Dict(dict) => Ok(dict.length()),
            Self::Tuple(tuple) => Ok(tuple.length()),
            Self::Set(set) => Ok(set.length()),
            Self::FrozenSet(set) => Ok(set.length()),
            Self::Range(range) => range.len(),
            Self::DictView(view) => Ok(view.length()),
            Self::Object(object) => match object.length()? {
                Some(length) => Ok(length),
                None => no_length(object.class().name),
            },
            Self::Class(class) if let Some(members) = class.members() => Ok(members.length()),
            other => no_length(other.type_name()),
        }
    }

    /// Read an item of a string or container, as `[]` does. The generated code
    /// calls the methods of an object itself.
    ///
    /// # Errors
    /// Raises an index or key error for an item that does not exist, what the
    /// conversion of an index raises, and a type error for any other kind.
    pub fn item(&self, key: Self) -> Result<Self> {
        match (self, key) {
            (Self::Str(value), Self::Slice(slice)) => {
                Ok(Self::from(strings::slice(value, slice.to_slice()?)))
            }
            (Self::Bytes(value), Self::Slice(slice)) => {
                Ok(Self::from(value.slice(slice.to_slice()?)))
            }
            (Self::List(list), Self::Slice(slice)) => Ok(Self::from(list.slice(slice.to_slice()?))),
            (Self::Tuple(tuple), Self::Slice(slice)) => {
                Ok(Self::from(tuple.slice(slice.to_slice()?)))
            }
            (Self::Range(range), Self::Slice(slice)) => {
                let (lower, upper, step) = slice.int_bounds()?;
                Ok(Self::from(range.slice(
                    lower.as_ref(),
                    upper.as_ref(),
                    step.as_ref(),
                )?))
            }
            (Self::Str(value), key) => strings::index(value, &key.index()?).map(Self::from),
            (Self::Bytes(value), key) => value.get(&key.index()?).map(Self::from),
            (Self::List(list), key) => list.get(&key.index()?),
            (Self::Tuple(tuple), key) => tuple.get(&key.index()?),
            (Self::Range(range), key) => range.get(&key.index()?).map(Self::from),
            (Self::Dict(dict), key) => dict.get(key),
            (other, _) => no_item(other.type_name(), "item access"),
        }
    }

    /// Store an item of a list or dict, as `[]=` does.
    ///
    /// # Errors
    /// Raises an index error outside a list, what the conversion of an index
    /// raises, and a type error for an unhashable key and for any other kind.
    pub fn set_item(&self, key: Self, value: Self) -> Result<()> {
        match (self, key) {
            (Self::List(list), Self::Slice(slice)) => list.assign_slice(slice.to_slice()?, value),
            (Self::List(list), key) => list.set(&key.index()?, value),
            (Self::Dict(dict), key) => dict.set(key, value),
            (other, _) => no_item(other.type_name(), "item assignment"),
        }
    }

    /// Delete an item of a list or dict, as `del` does.
    ///
    /// # Errors
    /// Raises an index or key error for an item that does not exist, and what
    /// [`set_item`](Self::set_item) raises for a key or another kind.
    pub fn delete_item(&self, key: Self) -> Result<()> {
        match (self, key) {
            (Self::List(list), Self::Slice(slice)) => {
                list.delete_slice(slice.to_slice()?);
                Ok(())
            }
            (Self::List(list), key) => list.delete(&key.index()?),
            (Self::Dict(dict), key) => dict.delete(key),
            (other, _) => no_item(other.type_name(), "item deletion"),
        }
    }

    /// Report whether `needle` is in a string or container, as `in` does. The
    /// generated code calls the methods of an object itself.
    ///
    /// # Errors
    /// Raises a type error for any other kind, for a needle that is not a string
    /// in a string, and for an unhashable needle in a dict or set. Raises what
    /// comparing an item raises.
    pub fn contains(&self, needle: &Self) -> Result<bool> {
        match self {
            Self::Str(value) => match needle {
                Self::Str(needle) => Ok(strings::contains(needle, value)),
                other => Err(raise!(
                    TypeError,
                    "'in <string>' requires string as left operand, not {}",
                    other.type_name()
                )),
            },
            Self::Bytes(value) => value.contains(needle),
            Self::List(list) => list.contains(needle),
            Self::Dict(dict) => dict.contains(needle),
            Self::Tuple(tuple) => tuple.contains(needle),
            Self::Set(set) => set.contains(needle),
            Self::FrozenSet(set) => set.contains(needle),
            Self::Range(range) => range.contains(needle),
            Self::DictView(view) => view.contains(needle),
            Self::Generator(generator) => search(generator.clone(), needle),
            Self::Object(_) => Err(Exception::MISMATCH),
            other => Err(raise!(
                TypeError,
                "argument of type '{}' is not a container or iterable",
                other.type_name()
            )),
        }
    }

    /// Unpack exactly `N` elements, as an assignment target does. A dict
    /// yields its keys, a string its characters and bytes their integers.
    ///
    /// # Errors
    /// Raises a value error when the length differs from `N`, and a type
    /// error for a value that is not iterable.
    pub fn unpack<const N: usize>(self) -> Result<[Value; N]> {
        match self {
            Self::Tuple(tuple) => tuple.unpack(),
            Self::Class(class) if let Some(members) = class.members() => {
                unpack(members.values(), false)
            }
            Self::List(list) => {
                check_unpack_len::<N>(list.len(), true)?;
                unpack(&list.snapshot(), true)
            }
            Self::Dict(dict) => {
                check_unpack_len::<N>(dict.len(), true)?;
                unpack(&dict.keys(), true)
            }
            Self::Set(set) => {
                check_unpack_len::<N>(set.len(), false)?;
                unpack(&set.keys(), false)
            }
            Self::FrozenSet(set) => {
                check_unpack_len::<N>(set.len(), false)?;
                unpack(&set.keys(), false)
            }
            Self::Range(range) => unpack(
                &range.iter().take(N + 1).map(Self::from).collect::<Vec<_>>(),
                false,
            ),
            Self::DictView(view) => {
                unpack(&view.iter().take(N + 1).collect::<Result<Vec<_>>>()?, false)
            }
            Self::Str(s) => {
                let items: Vec<Value> = s
                    .chars()
                    .take(N + 1)
                    .map(|c| Value::Str(c.into()))
                    .collect();
                unpack(&items, false)
            }
            Self::Bytes(bytes) => {
                check_unpack_len::<N>(bytes.contents().len(), false)?;
                unpack(&bytes.elements(), false)
            }
            // One item more than `N` shows that there are too many.
            Self::Object(object) => unpack(
                &object_items(&object)?
                    .take(N + 1)
                    .collect::<Result<Vec<_>>>()?,
                false,
            ),
            Self::Generator(generator) => {
                unpack(&generator.take(N + 1).collect::<Result<Vec<_>>>()?, false)
            }
            other => Err(other.not_iterable()),
        }
    }

    /// The elements that iterating the value yields, read now, or `None`
    /// for a value that is not iterable. A dict yields its keys, a
    /// string its characters and bytes their integers.
    pub(crate) fn elements(self) -> Option<Vec<Value>> {
        Some(match self {
            Self::List(list) => list.snapshot(),
            Self::Tuple(tuple) => tuple.values().to_vec(),
            Self::Dict(dict) => dict.keys(),
            Self::Set(set) => set.keys(),
            Self::FrozenSet(set) => set.keys(),
            Self::Range(range) => range.iter().map(Self::from).collect(),
            Self::DictView(view) => view.snapshot(),
            Self::Str(s) => characters(&s),
            Self::Bytes(bytes) => bytes.elements(),
            Self::Class(class) => class.members()?.values().to_vec(),
            _ => return None,
        })
    }

    /// Unpack `B` leading and `A` trailing elements, as an assignment target
    /// with a starred name does, and collect the elements between them in a
    /// list.
    ///
    /// # Errors
    /// Raises a value error when there are fewer than `B + A` elements, and
    /// a type error for a value that is not iterable.
    pub fn unpack_starred<const B: usize, const A: usize>(
        self,
    ) -> Result<([Value; B], PyList, [Value; A])> {
        match self {
            Self::Tuple(tuple) => tuple.unpack_starred(),
            Self::Class(class) if let Some(members) = class.members() => members.unpack_starred(),
            Self::List(list) => unpack_starred(list.snapshot()),
            Self::Dict(dict) => unpack_starred(dict.keys()),
            Self::Set(set) => unpack_starred(set.keys()),
            Self::FrozenSet(set) => unpack_starred(set.keys()),
            Self::Range(range) => unpack_starred(range.iter().map(Self::from).collect()),
            Self::DictView(view) => unpack_starred(view.snapshot()),
            Self::Str(s) => unpack_starred(characters(&s)),
            Self::Bytes(bytes) => unpack_starred(bytes.elements()),
            Self::Object(object) => {
                unpack_starred(object_items(&object)?.collect::<Result<Vec<_>>>()?)
            }
            Self::Generator(generator) => unpack_starred(generator.collect::<Result<Vec<_>>>()?),
            other => Err(other.not_iterable()),
        }
    }

    /// Read the elements of a starred element of a display, as `[*value]`
    /// does.
    ///
    /// # Errors
    /// Raises a type error for a value that is not iterable.
    pub fn starred(self) -> Result<Vec<Value>> {
        match self {
            Self::Object(object) => return object_items(&object)?.collect(),
            Self::Generator(generator) => return generator.collect(),
            _ => {}
        }
        let type_name = self.type_name();
        self.elements().ok_or_else(|| {
            raise!(
                TypeError,
                "Value after * must be an iterable, not {type_name}"
            )
        })
    }

    fn not_iterable(&self) -> Exception {
        raise!(
            TypeError,
            "cannot unpack non-iterable {} object",
            self.type_name()
        )
    }

    /// Compare with another value, as Python's `==` does. Numbers compare
    /// across kinds, containers compare by contents, and an element matches
    /// itself before `==` is tried.
    ///
    /// # Errors
    /// Raises `RecursionError` for two distinct containers that contain
    /// themselves.
    pub fn equals(&self, other: &Self) -> Result<bool> {
        compare::equal(self, other)
    }

    /// Compare with another value, as Python's `!=` does. An object on either
    /// side asks its `__ne__`, and other values are unequal when `==` says so.
    ///
    /// # Errors
    /// Raises what a `__ne__` or `__eq__` raises, and `RecursionError` as
    /// [`Self::equals`] does.
    pub fn not_equals(&self, other: &Self) -> Result<bool> {
        compare::not_equal(self, other)
    }

    /// Order with another value, as Python's `<`, `<=`, `>` and `>=` do.
    ///
    /// # Errors
    /// Raises a type error when the values do not support the operator, and
    /// `RecursionError` as [`Self::equals`] does.
    pub fn compare(&self, other: &Self, op: compare::Order) -> Result<bool> {
        compare::order(self, other, op)
    }

    /// Hash the value as Python's `hash` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable value, and what a `__hash__`
    /// raises.
    pub fn hash(&self) -> Result<PyInt> {
        Ok(PyInt::from(hash::hash(self)?))
    }

    /// Format the value as Python's `repr` does.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits, and
    /// what an object's `__repr__` raises.
    pub fn repr(&self) -> Result<String> {
        repr::render(self)
    }

    /// Format the value as Python's `ascii` does.
    ///
    /// # Errors
    /// Raises what [`Self::repr`] raises.
    pub fn ascii(&self) -> Result<String> {
        Ok(strings::ascii(&self.repr()?))
    }

    /// Format the value as Python's `str` does.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits, and
    /// what an object's `__str__` or `__repr__` raises.
    pub fn to_str(&self) -> Result<String> {
        match self {
            Self::Str(s) => Ok(s.clone()),
            Self::Object(object) => error::display(object),
            other => other.repr(),
        }
    }

    /// Format the value as Python's `format(value, spec)` does. `None` and
    /// containers take only an empty spec, which formats them as `str`.
    ///
    /// # Errors
    /// Raises the `ValueError` Python raises for an invalid spec, and a type
    /// error for a nonempty spec on `None` or a container.
    /// An empty spec propagates the errors of [`Self::to_str`].
    pub fn format(&self, spec: &str, python: Python) -> Result<String> {
        match self {
            Self::Str(s) => format::string(s, spec, python),
            Self::None
            | Self::Bytes(_)
            | Self::List(_)
            | Self::Dict(_)
            | Self::Tuple(_)
            | Self::Set(_)
            | Self::FrozenSet(_)
            | Self::Slice(_)
            | Self::Range(_)
            | Self::DictView(_)
            | Self::Function(_)
            | Self::Class(_)
            | Self::Coroutine(_)
            | Self::Generator(_)
            | Self::AsyncGenerator(_)
            | Self::Future(_)
            | Self::WeakRef(_) => {
                format::object(self.type_name(), spec)?;
                self.to_str()
            }
            // An object formats with its class's `__format__`, which `object`
            // gives only the empty spec, as `str`.
            Self::Object(object) => {
                if let Some(text) = object.own_format(spec)? {
                    Ok(text)
                } else {
                    format::object(self.type_name(), spec)?;
                    self.to_str()
                }
            }
            Self::Bool(b) => format::boolean(*b, spec, python),
            Self::Int(n) => format::int(n, spec, python),
            Self::Float(f) => format::float(*f, spec, python),
            Self::Complex(z) => format::complex(*z, spec, python),
        }
    }
}

// The error reports the length of a sized container that has too many values.
fn check_unpack_len<const N: usize>(len: usize, sized: bool) -> Result<()> {
    if len > N {
        let got = if sized {
            format!(", got {len}")
        } else {
            String::new()
        };
        return Err(raise!(
            ValueError,
            "too many values to unpack (expected {N}{got})"
        ));
    }
    if len < N {
        return Err(raise!(
            ValueError,
            "not enough values to unpack (expected {N}, got {len})"
        ));
    }
    Ok(())
}

pub(crate) fn unpack<const N: usize>(values: &[Value], sized: bool) -> Result<[Value; N]> {
    check_unpack_len::<N>(values.len(), sized)?;
    Ok(array::from_fn(|i| values[i].clone()))
}

pub(crate) fn unpack_starred<const B: usize, const A: usize>(
    mut values: Vec<Value>,
) -> Result<([Value; B], PyList, [Value; A])> {
    let len = values.len();
    if len < B + A {
        return Err(raise!(
            ValueError,
            "not enough values to unpack (expected at least {}, got {len})",
            B + A
        ));
    }
    let after = values.split_off(len - A);
    let rest = values.split_off(B);
    Ok((exact(values), PyList::new(rest), exact(after)))
}

fn exact<const N: usize>(values: Vec<Value>) -> [Value; N] {
    values.try_into().expect("split to length")
}

fn characters(s: &str) -> Vec<Value> {
    s.chars().map(|c| Value::Str(c.into())).collect()
}

// Drain nested containers iteratively, as CPython's trashcan does.
// Each final container or object handle moves its children here instead of
// recursing.
pub(crate) fn release(mut pending: Vec<Value>) {
    while let Some(value) = pending.pop() {
        match value {
            Value::List(mut list) => list.take_unique(&mut pending),
            Value::Dict(mut dict) => dict.take_unique(&mut pending),
            Value::Tuple(mut tuple) => tuple.take_unique(&mut pending),
            Value::Slice(mut slice) => slice.take_unique(&mut pending),
            Value::Set(mut set) => set.take_unique(&mut pending),
            Value::FrozenSet(mut set) => set.take_unique(&mut pending),
            Value::DictView(mut view) => view.take_unique(&mut pending),
            Value::Object(object) => object.take_unique(&mut pending),
            _ => {}
        }
    }
}

pub(crate) fn take_containers<'a>(
    values: impl IntoIterator<Item = &'a mut Value>,
    out: &mut Vec<Value>,
) {
    for value in values {
        if matches!(
            value,
            Value::List(_)
                | Value::Dict(_)
                | Value::Tuple(_)
                | Value::Slice(_)
                | Value::Set(_)
                | Value::FrozenSet(_)
                | Value::Range(_)
                | Value::DictView(_)
                | Value::Object(_)
        ) {
            out.push(mem::replace(value, Value::None));
        }
    }
}

pub(crate) fn position(index: &PyInt, len: usize) -> Option<usize> {
    let n = index.small()?;
    if n < 0 {
        len.checked_sub(usize::try_from(n.unsigned_abs()).ok()?)
    } else {
        usize::try_from(n).ok().filter(|&i| i < len)
    }
}
