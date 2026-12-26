//! Maps a ty `Type` to the Rust type the transpiler will emit.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::{error::Error, fmt, hash::Hash};

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use ruff_db::files::File;
use ruff_text_size::{Ranged, TextSize};
use ty_python_semantic::Db;
use ty_python_semantic::types::{KnownClass, ProgramEnvironment, Type, TypeVarKind, UnionType};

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
    /// Python `None`.
    None,
    /// `X | None`, stored as an `Option` of the inner representation.
    Optional(&'static RustType),
    /// Any other union, stored as a tagged value.
    Value,
    /// A function that a parameter receives, borrowed for the call.
    Callable(&'static Callable),
    /// A generator expression's iterator, shared by every name that holds it.
    Generator,
    /// An iterable that a parameter receives. Each pass over a container
    /// restarts it, while passes over a generator share its items.
    Iterable,
    /// An object of a class that the program defines.
    Object(&'static Class),
}

/// A class that the program defines.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct Class {
    /// The position of the class among the program's classes.
    pub index: usize,
    /// The name of the class.
    pub name: String,
}

/// The program's classes.
#[derive(Debug, Default)]
pub struct ClassTable {
    classes: Vec<&'static Class>,
    // By the file and position of each class name.
    index: HashMap<(File, TextSize), &'static Class>,
}

impl ClassTable {
    /// Add the class whose name stands at `position` in `file`.
    pub(crate) fn push(&mut self, file: File, position: TextSize, name: String) {
        static CLASSES: Interned<Class> = LazyLock::new(Mutex::default);
        let index = self.classes.len();
        let class = intern(&CLASSES, Class { index, name });
        self.classes.push(class);
        self.index.insert((file, position), class);
    }

    /// The type of the instances of the class at position `index`.
    pub(crate) fn object(&self, index: usize) -> RustType {
        RustType::Object(self.classes[index])
    }

    /// The position of the class whose name stands at `position` in `file`.
    pub(crate) fn position(&self, file: File, position: TextSize) -> Option<usize> {
        self.index.get(&(file, position)).map(|class| class.index)
    }

    /// Resolve types in the body of the class at position `enclosing`, or
    /// outside every class.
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
    // The class whose body holds the code, which `Self` means there.
    enclosing: Option<&'static Class>,
}

impl ClassScope<'_> {
    // The class whose instances have type `ty`.
    fn instance<'db>(
        self,
        db: &'db dyn Db,
        environment: &ProgramEnvironment<'db>,
        ty: Type<'db>,
    ) -> Option<&'static Class> {
        match ty {
            Type::Intersection(intersection) => intersection
                .iter_positive(db)
                .find_map(|item| self.instance(db, environment, item)),
            Type::TypeVar(variable)
                if matches!(
                    variable.typevar(db).kind(db),
                    TypeVarKind::TypingSelf { .. }
                ) =>
            {
                self.enclosing
            }
            Type::NominalInstance(_) => {
                let name = ty.definition(db, environment)?.focus_range(db)?;
                self.table
                    .index
                    .get(&(name.file(), name.range().start()))
                    .copied()
            }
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

    /// Report whether the type is a `set` or `frozenset`.
    #[must_use]
    pub fn is_set(self) -> bool {
        matches!(self, RustType::Set | RustType::FrozenSet)
    }

    /// Report whether generated code can copy the value instead of cloning it.
    #[must_use]
    pub fn is_copy(self) -> bool {
        match self {
            RustType::Bool
            | RustType::F64
            | RustType::Complex
            | RustType::None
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
            RustType::Object(_) => intern(&OBJECTS, self),
            // These already hold `None`.
            RustType::None | RustType::Optional(_) | RustType::Value => return self,
            // A function, a generator or an iterable joins nothing else.
            // Code that converts one to this tagged value fails, since no
            // conversion exists.
            RustType::Callable(_) | RustType::Generator | RustType::Iterable => {
                return RustType::Value;
            }
        })
    }

    /// Return the narrowest representation that holds values of both types.
    ///
    /// An iterable holds a generator, which passes over the same items.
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
            _ if self.is_numeric() && other.is_numeric() => RustType::Number,
            (RustType::Generator, RustType::Iterable)
            | (RustType::Iterable, RustType::Generator) => RustType::Iterable,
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
            RustType::None => f.write_str("()"),
            RustType::Optional(inner) => write!(f, "Option<{inner}>"),
            RustType::Value => f.write_str("Value"),
            RustType::Callable(callable) => {
                let params = callable.params.iter().map(ToString::to_string);
                write!(
                    f,
                    "Fn({}) -> {}",
                    params.collect::<Vec<_>>().join(", "),
                    callable.returns
                )
            }
            RustType::Generator => f.write_str("Generator"),
            RustType::Iterable => f.write_str("Iterable"),
            RustType::Object(class) => f.write_str(&class.name),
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
            RustType::None => quote!(()),
            RustType::Optional(inner) => quote!(Option<#inner>),
            RustType::Value => quote!(Value),
            // A parameter borrows the function, which can be a closure or,
            // in a call that could recurse, a trait object.
            RustType::Callable(callable) => {
                let bound = callable.bound();
                quote!(&(impl #bound + ?Sized))
            }
            RustType::Generator => quote!(rt::Generator),
            RustType::Iterable => quote!(rt::Iterable),
            RustType::Object(class) => {
                let class = format_ident!("C{}", class.index);
                quote!(rt::Object<crate::classes::#class>)
            }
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
    match ty {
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

/// Map an inferred Python type to a supported Rust type.
///
/// # Errors
///
/// Returns [`UnsupportedType::Dynamic`] for a dynamic type or a union containing one.
/// This includes dynamic values narrowed by a branch condition.
/// Returns [`UnsupportedType::NotMapped`] when no supported type matches.
pub fn to_rust_type<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> Result<RustType, UnsupportedType> {
    // Dynamic types are assignable to everything, so reject them before the assignability checks.
    if contains_dynamic(db, ty) {
        return Err(UnsupportedType::Dynamic);
    }
    // `Never` is assignable to every type, so it would match the first target.
    // ty gives it to code that cannot run, which the emitter skips.
    if matches!(ty, Type::Never) {
        return Err(UnsupportedType::NotMapped("Never".into()));
    }
    if ty.is_none(db) {
        return Ok(RustType::None);
    }
    // A `float` annotation means `int | float` under the typing spec, so it
    // joins to a tagged number and values keep their runtime kind.
    if let Type::Union(union) = ty {
        let mut joined = RustType::None;
        for (i, &element) in union.elements(db).iter().enumerate() {
            // No tagged value holds a generator or an iterable.
            let element = to_rust_type(db, environment, classes, element)
                .ok()
                .filter(|&element| !matches!(element, RustType::Generator | RustType::Iterable))
                .ok_or_else(|| {
                    UnsupportedType::NotMapped(ty.display(db, environment).to_string())
                })?;
            joined = if i == 0 {
                element
            } else {
                joined.join(element)
            };
        }
        return Ok(joined);
    }

    if let Some(class) = classes.instance(db, environment, ty) {
        return Ok(RustType::Object(class));
    }

    // A generator expression's type, and the annotations that name it or
    // an iterable. Containers box their items as tagged values, which hold
    // neither.
    let not_mapped = || UnsupportedType::NotMapped(ty.display(db, environment).to_string());
    if holds_generator(db, environment, ty, &mut Vec::new()) {
        return Err(not_mapped());
    }
    // Such a variable can stand for a container too, whose type a call
    // returns or passes on.
    if is_type_variable(db, ty)
        && GENERATORS
            .into_iter()
            .chain([KnownClass::Iterable])
            .any(|class| ty.known_specialization(db, environment, class).is_some())
    {
        return Err(not_mapped());
    }
    if GENERATORS
        .into_iter()
        .any(|class| ty.known_specialization(db, environment, class).is_some())
    {
        return Ok(RustType::Generator);
    }
    if ty
        .known_specialization(db, environment, KnownClass::Iterable)
        .is_some()
    {
        return Ok(RustType::Iterable);
    }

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
        (
            Type::homogeneous_tuple(db, environment, instance(KnownClass::Object)),
            RustType::Tuple,
        ),
    ];
    for (target, rust_type) in targets {
        if ty.is_assignable_to(db, environment, target) {
            return Ok(rust_type);
        }
    }

    if is_type_variable(db, ty) {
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

/// Report whether `ty` is a type variable of a function, which can be narrowed.
pub(crate) fn is_type_variable<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    match ty {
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

const GENERATORS: [KnownClass; 3] = [
    KnownClass::GeneratorType,
    KnownClass::Generator,
    KnownClass::Iterator,
];

// Report whether `ty` is a container, generator or iterable whose items may
// be generators or iterables. `enclosing` holds the types being walked, so that a recursive
// alias ends the walk.
fn holds_generator<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
    enclosing: &mut Vec<Type<'db>>,
) -> bool {
    if enclosing.contains(&ty) {
        return false;
    }
    enclosing.push(ty);
    let holds = items(db, environment, ty).into_iter().any(|item| {
        GENERATORS
            .into_iter()
            .chain([KnownClass::Iterable])
            .any(|class| item.known_specialization(db, environment, class).is_some())
            || holds_generator(db, environment, item, enclosing)
    });
    enclosing.pop();
    holds
}

/// Report whether a value of `ty` can be or hold an object of the program's
/// classes.
pub(crate) fn holds_object<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> bool {
    // A recursive alias repeats a type.
    let mut seen = HashSet::new();
    let mut pending = elements(db, ty);
    while let Some(ty) = pending.pop() {
        if classes.instance(db, environment, ty).is_some() {
            return true;
        }
        if seen.insert(ty) {
            pending.extend(items(db, environment, ty));
        }
    }
    false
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
    .chain([KnownClass::Iterable])
    .filter_map(|class| ty.known_specialization(db, environment, class))
    .flat_map(|specialization| specialization.types(db))
    .flat_map(|&item| elements(db, item))
    .collect()
}

fn elements<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<Type<'db>> {
    match ty {
        Type::Union(union) => union.elements(db).to_vec(),
        _ => vec![ty],
    }
}

/// Report whether every value of `ty` is one the runtime can hash: `None`,
/// a number, a string, bytes, a frozenset, an object of the program's classes,
/// or a tuple of such values.
pub(crate) fn hashable<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> bool {
    if contains_dynamic(db, ty) || matches!(ty, Type::Never) {
        return false;
    }
    if classes.instance(db, environment, ty).is_some() {
        return true;
    }
    match ty {
        Type::Union(union) => {
            return union
                .elements(db)
                .iter()
                .all(|&item| hashable(db, environment, classes, item));
        }
        Type::Intersection(intersection) => {
            return intersection
                .iter_positive(db)
                .any(|item| hashable(db, environment, classes, item));
        }
        _ => {}
    }
    if let Some(items) = ty.known_specialization(db, environment, KnownClass::Tuple) {
        return items
            .types(db)
            .iter()
            .all(|&item| matches!(item, Type::Never) || hashable(db, environment, classes, item));
    }
    let leaves = [
        KnownClass::NoneType,
        KnownClass::Int,
        KnownClass::Float,
        KnownClass::Complex,
        KnownClass::Str,
        KnownClass::Bytes,
        KnownClass::FrozenSet,
    ]
    .map(|class| class.to_instance(db, environment));
    let values = UnionType::from_elements(db, environment, leaves);
    ty.is_assignable_to(db, environment, values)
}
