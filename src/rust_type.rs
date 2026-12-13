//! Maps a ty `Type` to the Rust type the transpiler will emit.

use ty_python_semantic::Db;
use ty_python_semantic::types::{KnownClass, ProgramEnvironment, Type, UnionType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RustType {
    Bool,
    I64,
    F64,
    String,
}

impl RustType {
    #[must_use]
    pub fn as_rust(self) -> &'static str {
        match self {
            RustType::Bool => "bool",
            RustType::I64 => "i64",
            RustType::F64 => "f64",
            RustType::String => "String",
        }
    }
}

/// Why a Python type has no Rust equivalent yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnsupportedType {
    /// `Any` or `Unknown`: ty could not prove a type, e.g. an unannotated parameter.
    Dynamic,
    /// A real type the transpiler does not map yet, e.g. `list[float]`.
    NotMapped(String),
}

/// Map an inferred Python type to a supported Rust scalar.
///
/// # Errors
///
/// Returns [`UnsupportedType::Dynamic`] for a dynamic type or a union containing one.
/// Returns [`UnsupportedType::NotMapped`] when no supported scalar matches.
pub fn to_rust_type<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> Result<RustType, UnsupportedType> {
    // Dynamic types are assignable to everything, so reject them before the assignability checks.
    let alternatives = match ty {
        Type::Union(union) => union.elements(db),
        _ => std::slice::from_ref(&ty),
    };
    if alternatives
        .iter()
        .any(|item| matches!(item, Type::Dynamic(_)))
    {
        return Err(UnsupportedType::Dynamic);
    }

    let instance = |known_class: KnownClass| known_class.to_instance(db, environment);
    // A `float` annotation means `int | float` under the typing spec, so it maps to f64 too.
    let annotated_float = UnionType::from_two_elements(
        db,
        environment,
        instance(KnownClass::Int),
        instance(KnownClass::Float),
    );

    // Checked in order: `bool` subclasses `int`, and `int` is part of `annotated_float`.
    let targets = [
        (instance(KnownClass::Bool), RustType::Bool),
        (instance(KnownClass::Int), RustType::I64),
        (annotated_float, RustType::F64),
        (instance(KnownClass::Str), RustType::String),
    ];
    for (target, rust_type) in targets {
        if ty.is_assignable_to(db, environment, target) {
            return Ok(rust_type);
        }
    }

    Err(UnsupportedType::NotMapped(
        ty.display(db, environment).to_string(),
    ))
}
