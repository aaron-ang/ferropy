//! Maps a ty `Type` to the Rust type the transpiler will emit.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::{error::Error, fmt, hash::Hash, iter};

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use ruff_db::files::File;
use ruff_python_ast::ExprAttribute;
use ruff_text_size::{Ranged, TextSize};
use ty_python_semantic::types::{
    KnownClass, ProgramEnvironment, Specialization, Type, TypeVarKind, UnionType,
};
use ty_python_semantic::{Db, SemanticModel};

use crate::analysis::{
    aliases::{self, InferredType},
    dynamic,
};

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
#[derive(Debug, PartialEq, Eq, Hash)]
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

impl Class {
    // Report whether the type holds every value of `other`.
    pub(crate) fn holds(&'static self, other: &'static Class) -> bool {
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
pub(crate) enum Receivers {
    /// One class, whose objects are those of the class and its subclasses.
    Class(&'static Class),
    /// Several classes, each with its own family of subclasses.
    Union(&'static Union),
}

/// A class to add to a [`ClassTable`].
pub(crate) struct Declared {
    pub(crate) file: File,
    /// Where the class's name stands in the file.
    pub(crate) position: TextSize,
    /// Where the names of the members of an enumeration stand.
    pub(crate) members: Vec<TextSize>,
    pub(crate) name: String,
    /// The positions of the classes it inherits from, in method resolution
    /// order.
    pub(crate) bases: Vec<usize>,
    /// Whether it inherits from a built-in exception.
    pub(crate) exception: bool,
    /// Whether it inherits from `type` (is a metaclass).
    pub(crate) metaclass: bool,
}

/// The program's classes.
#[derive(Debug, Default)]
pub struct ClassTable {
    classes: Vec<&'static Class>,
    // The types of the objects of each class itself, without its subclasses.
    exact: Vec<&'static Class>,
    // By the file and position of each class name, and of each member of an
    // enumeration.
    index: HashMap<(File, TextSize), &'static Class>,
}

impl ClassTable {
    pub(crate) fn new(declared: &[Declared]) -> Self {
        static CLASSES: Interned<Class> = LazyLock::new(Mutex::default);
        // A class's bases come before it, so that it can refer to them.
        let mut order: Vec<_> = (0..declared.len()).collect();
        order.sort_by_key(|&index| declared[index].bases.len());
        let mut open: Vec<Option<&'static Class>> = vec![None; declared.len()];
        let mut exact = open.clone();
        for index in order {
            let class = &declared[index];
            let mut bases: Vec<_> = class.bases.iter().filter_map(|&base| open[base]).collect();
            let extended = declared.iter().any(|other| other.bases.contains(&index));
            let whole = intern(
                &CLASSES,
                Class {
                    index,
                    name: class.name.clone(),
                    bases: bases.clone(),
                    extended,
                    exception: class.exception,
                    metaclass: class.metaclass,
                },
            );
            open[index] = Some(whole);
            exact[index] = Some(whole);
            if extended {
                bases.insert(0, whole);
                let own = Class {
                    index,
                    name: class.name.clone(),
                    bases,
                    extended: false,
                    exception: class.exception,
                    metaclass: class.metaclass,
                };
                exact[index] = Some(intern(&CLASSES, own));
            }
        }
        let classes: Vec<_> = open.into_iter().flatten().collect();
        let index = declared
            .iter()
            .zip(&classes)
            .flat_map(|(declared, &class)| {
                let names = iter::once(declared.position).chain(declared.members.iter().copied());
                names.map(move |name| ((declared.file, name), class))
            })
            .collect();
        Self {
            classes,
            exact: exact.into_iter().flatten().collect(),
            index,
        }
    }

    /// The type of the instances of the class at position `index`, including
    /// those of its subclasses.
    pub(crate) fn object(&self, index: usize) -> RustType {
        RustType::Object(self.classes[index])
    }

    /// The position of the class whose name stands at `position` in `file`.
    pub(crate) fn position(&self, file: File, position: TextSize) -> Option<usize> {
        self.index.get(&(file, position)).map(|class| class.index)
    }

    /// The type of the objects whose own class is at position `index`.
    pub(crate) fn exact(&self, index: usize) -> RustType {
        RustType::Object(self.exact[index])
    }

    /// The positions of the classes whose objects `receivers` hold, each once.
    pub(crate) fn concrete(&self, receivers: Receivers) -> Vec<usize> {
        let mut concrete: Vec<usize> = match receivers {
            Receivers::Class(class) => self.family(class.index).collect(),
            Receivers::Union(union) => union
                .members
                .iter()
                .flat_map(|member| self.family(member.index))
                .collect(),
        };
        concrete.sort_unstable();
        concrete.dedup();
        concrete
    }

    /// The positions of the class at position `index` and its subclasses.
    pub(crate) fn family(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let class = self.classes[index];
        self.classes
            .iter()
            .filter(move |other| class.holds(other))
            .map(|other| other.index)
    }

    /// Resolve types in code that runs for objects of the class at position
    /// `enclosing`, or outside every class.
    pub(crate) fn scope(&self, enclosing: Option<usize>) -> ClassScope<'_> {
        ClassScope {
            table: self,
            enclosing: enclosing.map(|index| self.classes[index]),
        }
    }
}

/// The classes that types can name where some code stands.
#[derive(Debug, Clone, Copy)]
pub struct ClassScope<'a> {
    table: &'a ClassTable,
    // The class that `Self` means where the code stands.
    enclosing: Option<&'static Class>,
}

impl ClassScope<'_> {
    // The program's class that a type names by its definition, whether the
    // type is an instance, a class or a `type[...]` of one.
    fn defined<'db>(
        self,
        db: &'db dyn Db,
        environment: &ProgramEnvironment<'db>,
        ty: Type<'db>,
    ) -> Option<&'static Class> {
        let name = ty.definition(db, environment)?.focus_range(db)?;
        self.table
            .index
            .get(&(name.file(), name.range().start()))
            .copied()
    }

    // The class whose instances have type `ty`.
    fn instance<'db>(
        self,
        db: &'db dyn Db,
        environment: &ProgramEnvironment<'db>,
        ty: Type<'db>,
    ) -> Option<&'static Class> {
        let ty = aliases::expand(db, ty);
        match ty {
            // An instance of several classes has a class that inherits from
            // all of them, which only their own relation can name.
            Type::Intersection(intersection) => {
                let most = |scope: Self| {
                    let found: Vec<_> = intersection
                        .iter_positive(db)
                        .filter_map(|item| scope.instance(db, environment, item))
                        .collect();
                    let holds = |&class: &&'static Class| found.iter().all(|all| all.holds(class));
                    found.iter().copied().find(holds)
                };
                // A test for a class that `Self` does not inherit from fails.
                let class = most(self).or_else(|| {
                    most(Self {
                        enclosing: None,
                        ..self
                    })
                })?;
                let exception = KnownClass::BaseException.to_instance(db, environment);
                (class.exception || !ty.is_assignable_to(db, environment, exception))
                    .then_some(class)
            }
            Type::TypeVar(variable)
                if matches!(
                    variable.typevar(db).kind(db),
                    TypeVarKind::TypingSelf { .. }
                ) =>
            {
                self.enclosing
            }
            Type::EnumComplement(complement) => {
                let members = complement.remaining_literal_types(db, environment);
                self.instance(db, environment, *members.first()?)
            }
            Type::LiteralValue(literal) if literal.is_enum() => self.defined(db, environment, ty),
            Type::NominalInstance(_) => self.defined(db, environment, ty),
            _ => None,
        }
    }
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
    pub(crate) fn receivers(self) -> Option<Receivers> {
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

// Narrowing a dynamic value can wrap it in an intersection, even inside a union.
// A divergent type marks inference ty could not finish, so it is unknown too.
pub(crate) fn contains_dynamic<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    match aliases::expand(db, ty) {
        Type::Dynamic(_) | Type::Divergent(_) => true,
        Type::Union(union) => union
            .elements(db)
            .iter()
            .any(|&item| contains_dynamic(db, item)),
        Type::Intersection(intersection) => intersection
            .iter_positive(db)
            .any(|item| contains_dynamic(db, item)),
        _ => false,
    }
}

/// Report whether `ty` can only be an object of the program's classes, an
/// exception, a class, a coroutine, an iterator, or `None`, where a union must hold only such members. An
/// identity test against such a type needs no other type, so it compares values
/// that have identity.
pub(crate) fn holds_only_objects<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> bool {
    let ty = aliases::expand(db, ty);
    let union = matches!(ty, Type::Union(_));
    let elements = match ty {
        Type::Union(union) => union.elements(db).to_vec(),
        _ => vec![ty],
    };
    elements.into_iter().all(|element| {
        if element.is_none(db) {
            return union;
        }
        matches!(
            to_rust_type(db, environment, classes, element),
            Ok(RustType::Object(_)
                | RustType::Exception
                | RustType::Class
                | RustType::Coroutine
                | RustType::Generator
                | RustType::AsyncGenerator
                | RustType::Future
                | RustType::WeakRef)
        )
    })
}

// The representation of an object or a class value, which ty can give a
// class's instance or the class itself.
fn object_or_class<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> Option<RustType> {
    if is_class(db, environment, classes, ty) {
        return Some(RustType::Class);
    }
    classes.instance(db, environment, ty).map(RustType::Object)
}

/// Map an inferred Python type to a supported Rust type.
///
/// # Errors
///
/// Returns [`UnsupportedType::Dynamic`] for a type with an unknown part, except
/// `Any` and a union of it with known types, which are a [`RustType::Value`].
/// Returns [`UnsupportedType::NotMapped`] when no supported type matches.
pub fn to_rust_type<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> Result<RustType, UnsupportedType> {
    let ty = aliases::expand(db, ty);
    // Dynamic types are assignable to everything, so check them before the assignability checks.
    if contains_dynamic(db, ty) {
        let any = dynamic::is_any(db, ty).then_some(RustType::Value);
        return any.ok_or(UnsupportedType::Dynamic);
    }
    // `Never` is assignable to every type, so it would match the first target.
    // ty gives it to code that cannot run, which the emitter skips.
    if matches!(ty, Type::Never) {
        return Err(UnsupportedType::NotMapped("Never".into()));
    }
    if ty.is_none(db) {
        return Ok(RustType::None);
    }
    let not_mapped = || UnsupportedType::NotMapped(ty.display(db, environment).to_string());
    if let Type::Union(union) = ty {
        return join_union(db, environment, classes, union).ok_or_else(not_mapped);
    }

    if let Some(value) = object_or_class(db, environment, classes, ty) {
        return Ok(value);
    }
    if is_function(db, ty) {
        return Ok(RustType::Function);
    }
    // No other type has the attributes of the program's class.
    if let Type::Intersection(intersection) = ty
        && intersection
            .iter_positive(db)
            .any(|item| classes.instance(db, environment, item).is_some())
    {
        return Err(not_mapped());
    }

    // Containers box their items as tagged values, which hold no iterable.
    if holds_iterable(db, environment, ty) {
        return Err(not_mapped());
    }
    let specializes = |ty: Type<'db>, classes: &[KnownClass]| {
        let mut classes = classes.iter();
        classes.any(|&class| ty.known_specialization(db, environment, class).is_some())
    };
    // Such a variable can stand for a container too, whose type a call
    // returns or passes on.
    if is_type_variable(db, ty)
        && (specializes(ty, &GENERATORS) || specializes(ty, &[KnownClass::Iterable]))
    {
        return Err(not_mapped());
    }
    // A test for another class leaves the type with an exclusion.
    let part = included(db, ty).unwrap_or(ty);
    if specializes(part, &GENERATORS) || builtin_iterator(db, environment, part) {
        return Ok(RustType::Generator);
    }
    if let Some(awaitable) = awaitable(db, environment, ty) {
        return Ok(awaitable);
    }
    if weakref(db, environment, ty) {
        return Ok(RustType::WeakRef);
    }
    if let Some((iterable, _)) = async_iterable(db, environment, ty) {
        return Ok(iterable);
    }
    if specializes(ty, &[KnownClass::Iterable]) {
        return Ok(RustType::Iterable);
    }

    if let Some(known) = known_rust_type(db, environment, ty)? {
        return Ok(known);
    }
    if is_dict_view(db, environment, part) {
        return Ok(RustType::DictView);
    }

    // Any value, which a test can narrow only by what it is not.
    if anything(db, environment, ty) {
        return Ok(RustType::Value);
    }

    if is_type_variable(db, ty) {
        let instance = |known_class: KnownClass| known_class.to_instance(db, environment);
        let bounded = |classes: &[KnownClass]| {
            let classes = classes.iter().map(|&class| instance(class));
            let bound = UnionType::from_elements(db, environment, classes);
            ty.is_assignable_to(db, environment, bound)
        };
        let numbers = [KnownClass::Int, KnownClass::Float, KnownClass::Complex];
        return Ok(if bounded(&numbers) {
            RustType::Number
        } else {
            RustType::Value
        });
    }

    Err(not_mapped())
}

fn known_rust_type<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> Result<Option<RustType>, UnsupportedType> {
    let instance = |known_class: KnownClass| known_class.to_instance(db, environment);
    // A type variable bounded by `Any` is assignable to every type.
    if is_type_variable(db, ty)
        && [KnownClass::Bool, KnownClass::Str]
            .into_iter()
            .all(|class| ty.is_assignable_to(db, environment, instance(class)))
    {
        return Err(UnsupportedType::Dynamic);
    }
    // Checked in order, because `bool` subclasses `int`.
    let tuple = Type::homogeneous_tuple(db, environment, instance(KnownClass::Object));
    let targets = [
        (instance(KnownClass::Bool), RustType::Bool),
        (instance(KnownClass::Int), RustType::Int),
        (instance(KnownClass::Float), RustType::F64),
        (instance(KnownClass::Complex), RustType::Complex),
        (instance(KnownClass::Str), RustType::String),
        (instance(KnownClass::Bytes), RustType::Bytes),
        (instance(KnownClass::List), RustType::List),
        (instance(KnownClass::Dict), RustType::Dict),
        (instance(KnownClass::Set), RustType::Set),
        (instance(KnownClass::FrozenSet), RustType::FrozenSet),
        (instance(KnownClass::Slice), RustType::Slice),
        (instance(KnownClass::Range), RustType::Range),
        (tuple, RustType::Tuple),
        (instance(KnownClass::BaseException), RustType::Exception),
    ];
    for (target, rust_type) in targets {
        if ty.is_assignable_to(db, environment, target) {
            return Ok(Some(rust_type));
        }
    }
    Ok(None)
}

/// The representation of a value whose type is a coroutine, a future or an
/// `Awaitable`, which can be an object too, or `None` for any other type.
pub(crate) fn awaitable<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> Option<RustType> {
    let ty = included(db, ty)?;
    let specializes = |class: KnownClass| ty.known_specialization(db, environment, class).is_some();
    if COROUTINES.into_iter().any(specializes) {
        Some(RustType::Coroutine)
    } else if future(db, environment, ty).is_some() {
        Some(RustType::Future)
    } else if specializes(KnownClass::Awaitable) {
        Some(RustType::Value)
    } else {
        None
    }
}

/// Report whether `ty` is an instance of `weakref.ReferenceType` (`weakref.ref`).
pub(crate) fn weakref<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> bool {
    let Some(ty) = included(db, ty) else {
        return false;
    };
    if !matches!(aliases::expand(db, ty), Type::NominalInstance(_)) {
        return false;
    }
    builtin_class(
        db,
        environment,
        ty,
        &[
            ("ReferenceType", "_weakref"),
            ("ReferenceType", "weakref"),
            ("ref", "weakref"),
        ],
    )
}

/// The class of `asyncio` that `ty` is an instance of: `Future` or `Task`.
pub(crate) fn future<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> Option<&'static str> {
    if !matches!(aliases::expand(db, ty), Type::NominalInstance(_)) {
        return None;
    }
    ["Future", "Task"]
        .into_iter()
        .find(|name| builtin_class(db, environment, ty, &[(name, "_asyncio")]))
}

/// The representation of a value whose type is an asynchronous generator, an
/// `AsyncIterator` or an `AsyncIterable`, which can be an object too, and the
/// type of its items, or `None` for any other type.
pub(crate) fn async_iterable<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> Option<(RustType, Type<'db>)> {
    let ty = included(db, ty)?;
    let item = |class: KnownClass| {
        let specialization = ty.known_specialization(db, environment, class)?;
        specialization.types(db).first().copied()
    };
    if let Some(item) = ASYNC_GENERATORS.into_iter().find_map(item) {
        return Some((RustType::AsyncGenerator, item));
    }
    item(KnownClass::AsyncIterator).map(|item| (RustType::Value, item))
}

// The one type that every value of `ty` has. A test for another class leaves
// it with an exclusion.
fn included<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<Type<'db>> {
    match aliases::expand(db, ty) {
        Type::Intersection(intersection) => {
            let mut parts = intersection.iter_positive(db);
            parts.next().filter(|_| parts.next().is_none())
        }
        ty => Some(ty),
    }
}

// A `float` annotation means `int | float` under the typing spec, so it joins to
// a tagged number and values keep their runtime kind.
fn join_union<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    union: UnionType<'db>,
) -> Option<RustType> {
    if let Some(members) = union_of_classes(db, environment, classes, union) {
        return Some(members);
    }
    let elements = union
        .elements(db)
        .iter()
        .filter(|&&element| !impossible(db, environment, classes, element));
    let types = elements.map(|&element| {
        // No tagged value holds an iterable.
        to_rust_type(db, environment, classes, element)
            .ok()
            .filter(|&element| element != RustType::Iterable)
    });
    types
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .reduce(RustType::join)
}

// Report whether an intersection of an instance of a program class with a
// builtin container, number or string holds no object. No class of the program
// inherits from a builtin type, so narrowing by `isinstance` leaves such an
// element empty.
fn impossible<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    element: Type<'db>,
) -> bool {
    let Type::Intersection(intersection) = element else {
        return false;
    };
    let parts: Vec<_> = intersection.iter_positive(db).collect();
    let program = parts
        .iter()
        .any(|&part| classes.instance(db, environment, part).is_some());
    let builtin = parts.iter().any(|&part| {
        matches!(
            to_rust_type(db, environment, classes, part),
            Ok(RustType::Bool
                | RustType::Int
                | RustType::F64
                | RustType::Complex
                | RustType::Number
                | RustType::String
                | RustType::Bytes
                | RustType::List
                | RustType::Dict
                | RustType::Tuple
                | RustType::Set
                | RustType::FrozenSet
                | RustType::Slice
                | RustType::Range
                | RustType::DictView)
        )
    });
    program && builtin
}

// The representation of a union whose elements are all instances of the
// program's classes.
fn union_of_classes<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    union: UnionType<'db>,
) -> Option<RustType> {
    let found = union
        .elements(db)
        .iter()
        .map(|&element| classes.instance(db, environment, element))
        .collect::<Option<Vec<_>>>()?;
    Some(of_classes(found))
}

/// The type of a value that is an object of one of `classes`, which are not
/// empty: the one class when it holds all the others, or a union of the classes
/// that no other one holds.
pub(crate) fn of_classes(mut classes: Vec<&'static Class>) -> RustType {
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

/// Report whether `ty` is a class that a runtime class value can hold: a class
/// or a `type[...]` of the program's, of a built-in class, or of an exception,
/// or the `type` instance that holds any class. ty also gives the name of a
/// generic class the type of an alias such as `Box[int]` where the code around
/// it expects one, so validation tells the class from the alias object.
pub(crate) fn is_class<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> bool {
    let ty = aliases::expand(db, ty);
    // A narrowed class keeps its class part, such as `type[A] & ~AlwaysFalsy`.
    if let Type::Intersection(intersection) = ty {
        return intersection
            .iter_positive(db)
            .any(|item| is_class(db, environment, classes, item));
    }
    match ty {
        Type::ClassLiteral(_) | Type::GenericAlias(_) | Type::SubclassOf(_) => {}
        _ => {
            return ty == KnownClass::Type.to_instance(db, environment)
                || classes
                    .instance(db, environment, ty)
                    .is_some_and(|class| class.metaclass);
        }
    }
    classes.defined(db, environment, ty).is_some()
        || (classes.enclosing.is_some() && self_class(db, environment, ty))
        || variable_class(db, environment, ty)
        || builtin_class(db, environment, ty, BUILTIN_CLASSES)
        || ty.is_assignable_to(
            db,
            environment,
            KnownClass::BaseException.to_subclass_of(db, environment),
        )
}

// Report whether `ty` is `type[Self]`, which ty gives an unannotated `cls`. The
// class that `Self` means is the one whose body holds the code.
pub(crate) fn self_class<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> bool {
    matches!(ty, Type::SubclassOf(_))
        && ty
            .display(db, environment)
            .to_string()
            .starts_with("type[Self@")
}

// Report whether `ty` is `type[T]` for a type variable `T` of a function, which
// ty exposes only as text. A call that passes a class checks the class itself.
fn variable_class<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> bool {
    matches!(ty, Type::SubclassOf(_)) && {
        let text = ty.display(db, environment).to_string();
        text.contains('@') && !text.starts_with("type[Self@")
    }
}

// The built-in classes that a runtime class value holds, by name and module.
const BUILTIN_CLASSES: &[(&str, &str)] = &[
    ("bool", "builtins"),
    ("int", "builtins"),
    ("float", "builtins"),
    ("complex", "builtins"),
    ("str", "builtins"),
    ("bytes", "builtins"),
    ("list", "builtins"),
    ("dict", "builtins"),
    ("tuple", "builtins"),
    ("set", "builtins"),
    ("frozenset", "builtins"),
    ("slice", "builtins"),
    ("range", "builtins"),
    ("object", "builtins"),
    ("type", "builtins"),
    ("NoneType", "types"),
    ("ReferenceType", "_weakref"),
    ("ReferenceType", "weakref"),
    ("ref", "weakref"),
];

// Report whether `ty` is an instance of a dict view or collections.abc view.
fn is_dict_view<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> bool {
    matches!(aliases::expand(db, ty), Type::NominalInstance(_))
        && builtin_class(
            db,
            environment,
            ty,
            &[
                ("dict_keys", "_collections_abc"),
                ("dict_values", "_collections_abc"),
                ("dict_items", "_collections_abc"),
                ("KeysView", "_collections_abc"),
                ("ValuesView", "_collections_abc"),
                ("ItemsView", "_collections_abc"),
                ("KeysView", "typing"),
                ("ValuesView", "typing"),
                ("ItemsView", "typing"),
            ],
        )
}

// Report whether `ty` is a class that the typeshed module `module` defines under
// one of the names in `names`.
fn builtin_class<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
    names: &[(&str, &str)],
) -> bool {
    let Some(definition) = ty
        .definition(db, environment)
        .and_then(|found| found.definition())
    else {
        return false;
    };
    let module =
        ty_module_resolver::file_to_module(db, definition.program_file(db).resolver_file(db));
    let Some(module) = module else {
        return false;
    };
    let module = module.name(db).as_str();
    definition
        .name(db)
        .is_some_and(|name| names.contains(&(name.as_str(), module)))
}

/// Report whether `attr` reads a method of its value, which has the built-in
/// type `receiver`.
pub(crate) fn builtin_method(
    model: &SemanticModel,
    receiver: RustType,
    attr: &ExprAttribute,
) -> bool {
    let builtin = receiver.is_numeric()
        || receiver.is_set()
        || matches!(
            receiver,
            RustType::String
                | RustType::Bytes
                | RustType::List
                | RustType::Dict
                | RustType::Tuple
                | RustType::Range
                | RustType::DictView
        );
    let bound = |ty: &Type| matches!(ty, Type::BoundMethod(_) | Type::KnownBoundMethod(_));
    builtin
        && attr.inferred_type(model).is_some_and(|ty| match ty {
            // `float` also holds an `int`, which has a method of its own.
            Type::Union(union) => union.elements(model.db()).iter().all(bound),
            ty => bound(&ty),
        })
}

/// Report whether `ty` is that of a function, a bound method or a `Callable`,
/// which can be narrowed. A class is not one.
pub(crate) fn is_function<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    match aliases::expand(db, ty) {
        Type::FunctionLiteral(_)
        | Type::BoundMethod(_)
        | Type::KnownBoundMethod(_)
        | Type::Callable(_) => true,
        Type::Intersection(intersection) => intersection
            .iter_positive(db)
            .any(|item| is_function(db, item)),
        _ => false,
    }
}

/// Report whether a value of type `ty` can be a function, as [`is_function`]
/// tells for the parts of a union. A value of type `object` or of a type
/// variable can be one.
pub(crate) fn holds_function<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> bool {
    let holds =
        |ty| is_function(db, ty) || is_type_variable(db, ty) || anything(db, environment, ty);
    match aliases::expand(db, ty) {
        Type::Union(union) => union.elements(db).iter().copied().any(holds),
        ty => holds(ty),
    }
}

// Report whether `ty` is `object`, whose values can be of any type.
pub(crate) fn anything<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> bool {
    let object = KnownClass::Object.to_instance(db, environment);
    match aliases::expand(db, ty) {
        Type::Intersection(intersection) => {
            intersection.iter_positive(db).all(|part| part == object)
        }
        ty => ty == object,
    }
}

/// Report whether `ty` is `P.args` or `P.kwargs` for a `ParamSpec` `P`.
pub(crate) fn is_param_spec_attribute<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    match aliases::expand(db, ty) {
        Type::TypeVar(variable) => matches!(
            variable.typevar(db).kind(db),
            TypeVarKind::LegacyParamSpec | TypeVarKind::Pep695ParamSpec
        ),
        _ => false,
    }
}

/// Report whether `ty` is a type variable of a function, which can be narrowed.
pub(crate) fn is_type_variable<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    match aliases::expand(db, ty) {
        Type::TypeVar(variable) => matches!(
            variable.typevar(db).kind(db),
            TypeVarKind::LegacyTypeVar | TypeVarKind::Pep695TypeVar
        ),
        Type::Intersection(intersection) => intersection
            .iter_positive(db)
            .any(|item| is_type_variable(db, item)),
        _ => false,
    }
}

/// Report whether `ty` is `Self`, which can be narrowed.
pub(crate) fn is_self<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    match aliases::expand(db, ty) {
        Type::TypeVar(variable) => matches!(
            variable.typevar(db).kind(db),
            TypeVarKind::TypingSelf { .. }
        ),
        Type::Intersection(intersection) => {
            intersection.iter_positive(db).any(|item| is_self(db, item))
        }
        _ => false,
    }
}

const GENERATORS: [KnownClass; 3] = [
    KnownClass::GeneratorType,
    KnownClass::Generator,
    KnownClass::Iterator,
];

const ASYNC_GENERATORS: [KnownClass; 2] =
    [KnownClass::AsyncGeneratorType, KnownClass::AsyncGenerator];

const COROUTINES: [KnownClass; 2] = [KnownClass::CoroutineType, KnownClass::Coroutine];

// The builtin iterators that ty has no `KnownClass` for. Each is a generator
// at run time, so ty's class of the same name in the builtins module decides.
const BUILTIN_ITERATORS: [&str; 5] = ["enumerate", "zip", "map", "filter", "reversed"];

// Report whether `ty` is an instance of one of the builtin iterators.
fn builtin_iterator<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> bool {
    if !matches!(aliases::expand(db, ty), Type::NominalInstance(_)) {
        return false;
    }
    let Some(definition) = ty
        .definition(db, environment)
        .and_then(|found| found.definition())
    else {
        return false;
    };
    let module =
        ty_module_resolver::file_to_module(db, definition.program_file(db).resolver_file(db));
    module.is_some_and(|module| module.name(db).as_str() == "builtins")
        && definition
            .name(db)
            .is_some_and(|name| BUILTIN_ITERATORS.contains(&name.as_str()))
}

/// Report whether `parts` finds every type of `pending` valid, and the types
/// that it returns for a valid one too. This visits each type once, so that a
/// recursive alias ends the walk.
pub(crate) fn every<'db>(
    mut pending: Vec<Type<'db>>,
    mut parts: impl FnMut(Type<'db>) -> Option<Vec<Type<'db>>>,
) -> bool {
    let mut seen = HashSet::new();
    while let Some(ty) = pending.pop() {
        if seen.insert(ty) {
            let Some(parts) = parts(ty) else {
                return false;
            };
            pending.extend(parts);
        }
    }
    true
}

// Report whether `ty` is a container, generator or iterable whose items may
// be iterables.
fn holds_iterable<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> bool {
    !every(items(db, environment, ty), |item| {
        item.known_specialization(db, environment, KnownClass::Iterable)
            .is_none()
            .then(|| items(db, environment, item))
    })
}

/// Report whether a value of `ty` can be or hold an exception or an object of
/// the program's classes, apart from one that its type only gives as an iterator.
pub(crate) fn holds_object<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> bool {
    let exception = KnownClass::BaseException.to_instance(db, environment);
    !every(elements(db, ty), |ty| {
        let object = classes.instance(db, environment, ty).is_some()
            || anything(db, environment, ty)
            || !matches!(ty, Type::Never | Type::Dynamic(_))
                && ty.is_assignable_to(db, environment, exception);
        (!object).then(|| items(db, environment, ty))
    })
}

// The types of the items of a container, generator or iterable.
fn items<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> Vec<Type<'db>> {
    [
        KnownClass::List,
        KnownClass::Dict,
        KnownClass::Set,
        KnownClass::FrozenSet,
        KnownClass::Tuple,
    ]
    .into_iter()
    .chain(GENERATORS)
    .chain(ASYNC_GENERATORS)
    .chain([KnownClass::Iterable, KnownClass::AsyncIterator])
    .filter_map(|class| specialization(db, environment, ty, class))
    .flat_map(|specialization| specialization.types(db))
    .flat_map(|&item| elements(db, item))
    .collect()
}

/// The specialization of `class` that `ty` is an instance of. A check such as
/// `if items:` narrows `list[int]` to an intersection, whose values are still
/// instances of every positive part.
pub(crate) fn specialization<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
    class: KnownClass,
) -> Option<Specialization<'db>> {
    match aliases::expand(db, ty) {
        Type::Intersection(intersection) => intersection
            .iter_positive(db)
            .find_map(|part| specialization(db, environment, part, class)),
        ty => ty.known_specialization(db, environment, class),
    }
}

/// The members of a union, or the type itself, with aliases replaced by the
/// types that they name.
pub(crate) fn elements<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<Type<'db>> {
    match aliases::expand(db, ty) {
        Type::Union(union) => union.elements(db).to_vec(),
        ty => vec![ty],
    }
}

/// Report whether every value of `ty` is one the runtime can hash: `None`,
/// a number, a string, bytes, a function, a class, a coroutine, an iterator, an
/// asynchronous generator, a future, a frozenset, an exception, an object of the
/// program's classes, or a tuple of such values.
pub(crate) fn hashable<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> bool {
    every(vec![ty], |ty| hashed(db, environment, classes, ty))
}

// The types whose values the hash of a value of `ty` includes, or `None` when
// the runtime cannot hash the value.
fn hashed<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    let ty = aliases::expand(db, ty);
    if contains_dynamic(db, ty) || matches!(ty, Type::Never) {
        return None;
    }
    if is_function(db, ty)
        || classes.instance(db, environment, ty).is_some()
        || matches!(
            to_rust_type(db, environment, classes, ty),
            Ok(RustType::Class
                | RustType::Coroutine
                | RustType::Generator
                | RustType::AsyncGenerator
                | RustType::Future
                | RustType::WeakRef)
        )
    {
        return Some(Vec::new());
    }
    match ty {
        Type::Union(union) => return Some(union.elements(db).to_vec()),
        Type::Intersection(intersection) => {
            // One part whose values are hashable is enough.
            return intersection
                .iter_positive(db)
                .any(|part| hashable(db, environment, classes, part))
                .then(Vec::new);
        }
        _ => {}
    }
    if let Some(items) = ty.known_specialization(db, environment, KnownClass::Tuple) {
        let items = items.types(db).iter().copied();
        return Some(items.filter(|item| !matches!(item, Type::Never)).collect());
    }
    if let Some(items) = ty.known_specialization(db, environment, KnownClass::Slice) {
        let items = items.types(db).iter().copied();
        return Some(items.filter(|item| !matches!(item, Type::Never)).collect());
    }
    let leaves = [
        KnownClass::NoneType,
        KnownClass::Int,
        KnownClass::Float,
        KnownClass::Complex,
        KnownClass::Str,
        KnownClass::Bytes,
        KnownClass::FrozenSet,
        KnownClass::Range,
        KnownClass::BaseException,
    ]
    .map(|class| class.to_instance(db, environment));
    let values = UnionType::from_elements(db, environment, leaves);
    ty.is_assignable_to(db, environment, values).then(Vec::new)
}

#[cfg(test)]
mod tests;
