//! Rust representations supported by the emitter, independent of `ty`.

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::{
    error::Error,
    fmt,
    hash::{Hash, Hasher},
    iter, ptr,
};

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};

// TODO(https://github.com/aaron-ang/ferropy/issues/10): ty releases after 0.0.25
// expose tuple element types (https://github.com/astral-sh/ruff/pull/31972).
// After upgrading, store native container elements instead of tagged values.
/// Rust representations supported by the emitter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RustType {
    /// Python `bool`.
    Bool,
    /// Python `int` with arbitrary precision.
    Int,
    /// Python `float`.
    F64,
    /// A concrete Python complex value.
    Complex,
    /// A numeric value whose runtime kind is unknown.
    Number,
    /// Owned UTF-8 text for Python `str`.
    String,
    /// An immutable Python `bytes`.
    Bytes,
    /// A shared Python `list` of tagged values.
    List,
    /// A shared Python `dict` of tagged values.
    Dict,
    /// An immutable Python `tuple` of tagged values.
    Tuple,
    /// A shared Python `set` of tagged values.
    Set,
    /// An immutable Python `frozenset` of tagged values.
    FrozenSet,
    /// A Python `slice` object.
    Slice,
    /// An immutable Python `range` sequence.
    Range,
    /// A live Python dict view (`dict_keys`, `dict_values`, or `dict_items`).
    DictView,
    /// Python `None`.
    None,
    /// `X | None`, stored as an `Option` of the inner representation.
    Optional(&'static RustType),
    /// Any other union, stored as a tagged value.
    Value,
    /// A class, as a value: one of the program's, a built-in class, or an
    /// exception's. It is `rt::Class`, which is `Copy`.
    Class,
    /// A function that a parameter receives, borrowed for the call.
    Callable(&'static Callable),
    /// A function that a variable, a container or a tagged value holds, which
    /// takes and returns tagged values.
    Function,
    /// A generator expression's iterator, shared by every name that holds it.
    Generator,
    /// A call of an `async` function that the program holds.
    Coroutine,
    /// A call of an `async` function that yields.
    AsyncGenerator,
    /// A future or a task of `asyncio`.
    Future,
    /// A weak reference (`weakref.ref`).
    WeakRef,
    /// An iterable that a parameter receives. Each pass over a container
    /// restarts it, while passes over a generator share its items.
    Iterable,
    /// An object of a class that the program defines.
    Object(&'static Class),
    /// An object of one of several classes of the program, stored as a tagged
    /// value.
    Union(&'static Union),
    /// An exception whose class only the running program knows, or a built-in
    /// one.
    Exception,
}

/// A class that the program defines.
#[derive(Debug)]
pub struct Class {
    /// The position of the class among the program's classes.
    pub index: usize,
    /// The name of the class.
    pub name: String,
    /// The types that also hold its instances: those of the classes it
    /// inherits from, in method resolution order.
    pub bases: Vec<&'static Class>,
    /// Whether the type also holds instances of the class's subclasses.
    pub extended: bool,
    /// Whether the class inherits from a built-in exception.
    pub exception: bool,
    /// Whether the class inherits from `type` (is a metaclass).
    pub metaclass: bool,
}

// Each of the bases, which list their own, is the one shared copy. Following the
// references would take time exponential in the depth of the hierarchy.
impl PartialEq for Class {
    fn eq(&self, other: &Self) -> bool {
        let own = |class: &Self| {
            (
                class.index,
                class.extended,
                class.exception,
                class.metaclass,
            )
        };
        own(self) == own(other)
            && self.name == other.name
            && self.bases.len() == other.bases.len()
            && iter::zip(&self.bases, &other.bases).all(|(&base, &other)| ptr::eq(base, other))
    }
}

impl Eq for Class {}

impl Hash for Class {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.index, &self.name, self.bases.len(), self.extended).hash(state);
    }
}

impl Class {
    /// Return the one shared copy of a class descriptor, so that equal classes
    /// compare equal as references too.
    #[must_use]
    pub fn intern(class: Class) -> &'static Class {
        static CLASSES: Interned<Class> = LazyLock::new(Mutex::default);
        intern(&CLASSES, class)
    }

    /// Report whether the type holds every value of `other`.
    #[must_use]
    pub fn holds(&'static self, other: &'static Class) -> bool {
        self == other || other.bases.contains(&self)
    }
}

/// Several classes of the program that a value can be an object of, sorted by
/// index. No member holds another member, so each one is a distinct family.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct Union {
    /// The members, in index order.
    pub members: Vec<&'static Class>,
}

impl Union {
    /// Return the one shared copy of a union, so that equal unions compare
    /// equal as references too.
    #[must_use]
    pub fn intern(members: Vec<&'static Class>) -> &'static Union {
        static UNIONS: Interned<Union> = LazyLock::new(Mutex::default);
        intern(&UNIONS, Union { members })
    }

    /// Return the member that covers the other type, or the join of the two
    /// when neither covers the other.
    #[must_use]
    pub fn join(&'static self, other: RustType) -> RustType {
        let holds = |class: &'static Class| self.members.iter().any(|member| member.holds(class));
        match other {
            RustType::Object(class) if holds(class) => RustType::Union(self),
            RustType::Object(class) if self.members.iter().all(|member| class.holds(member)) => {
                other
            }
            RustType::Union(union) if union.members.iter().all(|&class| holds(class)) => {
                RustType::Union(self)
            }
            RustType::Union(union)
                if self
                    .members
                    .iter()
                    .all(|member| union.members.iter().any(|class| class.holds(member))) =>
            {
                other
            }
            _ => {
                let classes = match other {
                    RustType::Union(union) => union.members.clone(),
                    _ => Vec::new(),
                };
                let members = self
                    .members
                    .iter()
                    .chain(&classes)
                    .map(|&class| RustType::Object(class));
                let others = match other {
                    RustType::Union(_) => None,
                    other => Some(other),
                };
                members
                    .chain(others)
                    .reduce(RustType::join)
                    .unwrap_or(RustType::Value)
            }
        }
    }
}

/// The classes whose objects a value of a type can be, as [`RustType::receivers`]
/// gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receivers {
    /// One class, whose objects are those of the class and its subclasses.
    Class(&'static Class),
    /// Several classes, each with its own family of subclasses.
    Union(&'static Union),
}

type Interned<T> = LazyLock<Mutex<HashSet<&'static T>>>;

// Return the one shared copy of `value`, so that equal values compare equal
// as references too.
fn intern<T: Eq + Hash>(known: &'static Interned<T>, value: T) -> &'static T {
    let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&found) = known.get(&value) {
        return found;
    }
    let leaked = Box::leak(Box::new(value));
    known.insert(leaked);
    leaked
}

/// The signature of a function value: positional parameters and a return.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct Callable {
    /// The type of each positional parameter, in order.
    pub params: Vec<RustType>,
    /// The type the function returns.
    pub returns: RustType,
}

impl Callable {
    /// Return the one shared copy of a signature, so that equal signatures
    /// compare equal as references too.
    #[must_use]
    pub fn intern(params: Vec<RustType>, returns: RustType) -> &'static Callable {
        static CALLABLES: Interned<Callable> = LazyLock::new(Mutex::default);
        intern(&CALLABLES, Callable { params, returns })
    }

    /// The trait bound of a closure with this signature.
    #[must_use]
    pub fn bound(&self) -> TokenStream {
        let Callable { params, returns } = self;
        quote!(Fn(#(#params),*) -> rt::Result<#returns>)
    }
}

impl RustType {
    /// Report whether the type is a Python number, including `bool`.
    #[must_use]
    pub fn is_numeric(self) -> bool {
        matches!(
            self,
            RustType::Bool | RustType::Int | RustType::F64 | RustType::Complex | RustType::Number
        )
    }

    /// Report whether the type is a sequence that `*` repeats.
    #[must_use]
    pub fn is_sequence(self) -> bool {
        matches!(
            self,
            RustType::List | RustType::Tuple | RustType::String | RustType::Bytes
        )
    }

    /// Report whether the type is a `set` or `frozenset`.
    #[must_use]
    pub fn is_set(self) -> bool {
        matches!(self, RustType::Set | RustType::FrozenSet)
    }

    /// Report whether the type is stored as a tagged [`RustType::Value`] or a
    /// [`RustType::Union`] of classes, which can hold any of several objects.
    #[must_use]
    pub fn is_tagged(self) -> bool {
        matches!(self, RustType::Value | RustType::Union(_))
    }

    /// Report whether a value of this type can only be an object of the
    /// program's classes, an exception, a coroutine, an iterator or `None`, so that an identity test
    /// against it needs no other type.
    #[must_use]
    pub fn is_object_or_none(self) -> bool {
        match self {
            RustType::Object(_)
            | RustType::Exception
            | RustType::Union(_)
            | RustType::Coroutine
            | RustType::Generator
            | RustType::AsyncGenerator
            | RustType::Future
            | RustType::WeakRef => true,
            RustType::Optional(inner) => inner.is_object_or_none(),
            _ => false,
        }
    }

    /// Return the classes whose objects a value of this type can be, or `None`
    /// for a type that holds no object of the program's classes.
    #[must_use]
    pub fn receivers(self) -> Option<Receivers> {
        match self {
            RustType::Object(class) => Some(Receivers::Class(class)),
            RustType::Union(union) => Some(Receivers::Union(union)),
            _ => None,
        }
    }

    /// Report whether generated code can copy the value instead of cloning it.
    #[must_use]
    pub fn is_copy(self) -> bool {
        match self {
            RustType::Bool
            | RustType::F64
            | RustType::Complex
            | RustType::None
            | RustType::Class
            | RustType::Callable(_) => true,
            RustType::Optional(inner) => inner.is_copy(),
            _ => false,
        }
    }

    /// Return the representation of `self | None`.
    #[must_use]
    pub fn optional(self) -> RustType {
        static OBJECTS: Interned<RustType> = LazyLock::new(Mutex::default);
        RustType::Optional(match self {
            RustType::Bool => &RustType::Bool,
            RustType::Int => &RustType::Int,
            RustType::F64 => &RustType::F64,
            RustType::Complex => &RustType::Complex,
            RustType::Number => &RustType::Number,
            RustType::String => &RustType::String,
            RustType::Bytes => &RustType::Bytes,
            RustType::List => &RustType::List,
            RustType::Dict => &RustType::Dict,
            RustType::Tuple => &RustType::Tuple,
            RustType::Set => &RustType::Set,
            RustType::FrozenSet => &RustType::FrozenSet,
            RustType::Slice => &RustType::Slice,
            RustType::Range => &RustType::Range,
            RustType::DictView => &RustType::DictView,
            RustType::Exception => &RustType::Exception,
            RustType::Object(_) => intern(&OBJECTS, self),
            RustType::Function => &RustType::Function,
            RustType::Class => &RustType::Class,
            RustType::Coroutine => &RustType::Coroutine,
            RustType::AsyncGenerator => &RustType::AsyncGenerator,
            RustType::Future => &RustType::Future,
            RustType::WeakRef => &RustType::WeakRef,
            RustType::Generator => &RustType::Generator,
            // These already hold `None`.
            RustType::None | RustType::Optional(_) | RustType::Value => return self,
            // A borrowed function or an iterable joins nothing else. Code that
            // converts one to this tagged value fails, since no conversion
            // exists.
            RustType::Union(_) | RustType::Callable(_) | RustType::Iterable => {
                return RustType::Value;
            }
        })
    }

    /// Return the narrowest representation that holds values of both types.
    ///
    /// An iterable holds a generator, which passes over the same items, and a
    /// stored function holds one that a parameter borrows.
    ///
    /// Numbers of different kinds join to a tagged number, so a `bool` stored
    /// with an `int` keeps printing as `True`.
    #[must_use]
    pub fn join(self, other: RustType) -> RustType {
        match (self, other) {
            _ if self == other => self,
            (RustType::None, other) | (other, RustType::None) => other.optional(),
            (RustType::Optional(inner), other) | (other, RustType::Optional(inner)) => {
                inner.join(other).optional()
            }
            (RustType::Union(union), other) | (other, RustType::Union(union)) => union.join(other),
            _ if self.is_numeric() && other.is_numeric() => RustType::Number,
            // The class that both inherit from, unless several unrelated
            // ones hold both.
            (RustType::Object(a), RustType::Object(b)) => {
                let shared: Vec<_> = iter::once(a)
                    .chain(a.bases.iter().copied())
                    .filter(|base| base.holds(b))
                    .collect();
                let nearest = |base: &&'static Class| shared.iter().all(|other| other.holds(base));
                match shared.iter().copied().find(nearest) {
                    Some(nearest) => RustType::Object(nearest),
                    None if a.exception && b.exception => RustType::Exception,
                    None => RustType::Value,
                }
            }
            (RustType::Object(class), RustType::Exception)
            | (RustType::Exception, RustType::Object(class))
                if class.exception =>
            {
                RustType::Exception
            }
            (RustType::Generator, RustType::Iterable)
            | (RustType::Iterable, RustType::Generator) => RustType::Iterable,
            (RustType::Function, RustType::Callable(_))
            | (RustType::Callable(_), RustType::Function | RustType::Callable(_)) => {
                RustType::Function
            }
            _ => RustType::Value,
        }
    }
}

impl fmt::Display for RustType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RustType::Bool => f.write_str("bool"),
            RustType::Int => f.write_str("PyInt"),
            RustType::F64 => f.write_str("f64"),
            RustType::Complex => f.write_str("Complex64"),
            RustType::Number => f.write_str("PyNumber"),
            RustType::String => f.write_str("String"),
            RustType::Bytes => f.write_str("PyBytes"),
            RustType::List => f.write_str("PyList"),
            RustType::Dict => f.write_str("PyDict"),
            RustType::Tuple => f.write_str("PyTuple"),
            RustType::Set => f.write_str("PySet"),
            RustType::FrozenSet => f.write_str("PyFrozenSet"),
            RustType::Slice => f.write_str("PySlice"),
            RustType::Range => f.write_str("PyRange"),
            RustType::DictView => f.write_str("PyDictView"),
            RustType::None => f.write_str("()"),
            RustType::Optional(inner) => write!(f, "Option<{inner}>"),
            RustType::Value | RustType::Union(_) => f.write_str("Value"),
            RustType::Callable(callable) => {
                let params = callable.params.iter().map(ToString::to_string);
                write!(
                    f,
                    "Fn({}) -> {}",
                    params.collect::<Vec<_>>().join(", "),
                    callable.returns
                )
            }
            RustType::Function => f.write_str("Function"),
            RustType::Class => f.write_str("Class"),
            RustType::Generator => f.write_str("Generator"),
            RustType::Coroutine => f.write_str("Coroutine"),
            RustType::AsyncGenerator => f.write_str("AsyncGenerator"),
            RustType::Future => f.write_str("Future"),
            RustType::WeakRef => f.write_str("WeakRef"),
            RustType::Iterable => f.write_str("Iterable"),
            RustType::Object(class) => f.write_str(&class.name),
            RustType::Exception => f.write_str("Exception"),
        }
    }
}

impl ToTokens for RustType {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(match self {
            RustType::Bool => quote!(bool),
            RustType::Int => quote!(PyInt),
            RustType::F64 => quote!(f64),
            RustType::Complex => quote!(Complex64),
            RustType::Number => quote!(PyNumber),
            RustType::String => quote!(String),
            RustType::Bytes => quote!(PyBytes),
            RustType::List => quote!(PyList),
            RustType::Dict => quote!(PyDict),
            RustType::Tuple => quote!(PyTuple),
            RustType::Set => quote!(PySet),
            RustType::FrozenSet => quote!(PyFrozenSet),
            RustType::Slice => quote!(PySlice),
            RustType::Range => quote!(rt::PyRange),
            RustType::DictView => quote!(rt::PyDictView),
            RustType::None => quote!(()),
            RustType::Optional(inner) => quote!(Option<#inner>),
            RustType::Value | RustType::Union(_) => quote!(Value),
            // A parameter borrows the function, which can be a closure or,
            // in a call that could recurse, a trait object.
            RustType::Callable(callable) => {
                let bound = callable.bound();
                quote!(&(impl #bound + ?Sized))
            }
            RustType::Function => quote!(rt::Function),
            RustType::Class => quote!(rt::Class),
            RustType::Generator => quote!(rt::Generator),
            RustType::Coroutine => quote!(rt::Coroutine),
            RustType::AsyncGenerator => quote!(rt::AsyncGenerator),
            RustType::Future => quote!(rt::asyncio::Future),
            RustType::WeakRef => quote!(rt::WeakRef),
            RustType::Iterable => quote!(rt::Iterable),
            RustType::Object(class) => {
                let extended = class.extended;
                let class = format_ident!("{}{}", if extended { "E" } else { "C" }, class.index);
                if extended {
                    quote!(crate::classes::#class)
                } else {
                    quote!(rt::Object<crate::classes::#class>)
                }
            }
            RustType::Exception => quote!(rt::Exception),
        });
    }
}

/// Why a Python type has no Rust equivalent yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnsupportedType {
    /// `Any` or `Unknown`: ty could not prove a type, e.g. an unannotated parameter.
    Dynamic,
    /// A real type the transpiler does not map yet, e.g. `bytearray`.
    NotMapped(String),
}

impl fmt::Display for UnsupportedType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dynamic => f.write_str("dynamic Python type"),
            Self::NotMapped(name) => write!(f, "unsupported Python type {name}"),
        }
    }
}

impl Error for UnsupportedType {}

/// The type of a value that is an object of one of `classes`, which are not
/// empty: the one class when it holds all the others, or a union of the classes
/// that no other one holds.
#[must_use]
pub fn of_classes(mut classes: Vec<&'static Class>) -> RustType {
    classes.sort_by_key(|class| class.index);
    classes.dedup();
    let top: Vec<_> = classes
        .iter()
        .copied()
        .filter(|&class| {
            !classes
                .iter()
                .any(|&other| other != class && other.holds(class))
        })
        .collect();
    match top.as_slice() {
        &[class] => RustType::Object(class),
        _ => RustType::Union(Union::intern(top)),
    }
}
