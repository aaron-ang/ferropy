use proc_macro2::TokenStream;
use quote::quote;
use ty_python_semantic::{
    Db,
    types::{KnownClass, ProgramEnvironment, Type, UnionType},
};

use super::sites::Check;
use crate::rust_type;

/// How generated code holds a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Repr {
    /// A Rust `bool` that native code computed, such as a comparison's.
    Bool,
    /// `Int`: a native `i64` or any object.
    Int,
    /// `Float`: a native `f64` or any object.
    Float,
    /// `Bound<PyAny>`.
    Obj,
}

impl Repr {
    /// The holding for a variable that stores values of both holdings.
    /// Only values that are all `Bool` stay Rust `bool`s, since a `bool`
    /// cannot hold any other object, while `Int` and `Float` hold any.
    pub(super) fn join(self, other: Self) -> Self {
        match (self, other) {
            _ if self == other => self,
            (Self::Obj, _) | (_, Self::Obj) => Self::Obj,
            (Self::Float, _) | (_, Self::Float) => Self::Float,
            _ => Self::Int,
        }
    }

    pub(super) fn rust(self) -> TokenStream {
        match self {
            Self::Bool => quote!(bool),
            Self::Int => quote!(Int<'py>),
            Self::Float => quote!(Float<'py>),
            Self::Obj => quote!(Bound<'py, PyAny>),
        }
    }
}

/// Generated code for a value, and how it holds the value.
#[derive(Clone)]
pub(super) struct Value {
    pub(super) code: TokenStream,
    pub(super) repr: Repr,
}

impl Value {
    pub(super) fn new(code: TokenStream, repr: Repr) -> Self {
        Self { code, repr }
    }

    pub(super) fn object(code: TokenStream) -> Self {
        Self::new(code, Repr::Obj)
    }

    /// The value as an object. A native number becomes a new object, so
    /// identity only holds for values read from Python, as for `CPython`'s
    /// computed results.
    pub(super) fn into_object(self) -> TokenStream {
        let code = self.code;
        match self.repr {
            Repr::Bool => quote!(PyBool::new(py, #code).to_owned().into_any()),
            Repr::Int | Repr::Float => quote!((#code).into_object(py)),
            Repr::Obj => code,
        }
    }

    /// The value held as `repr`, which must not be `Bool` unless the value
    /// is: no other object converts to a Rust `bool` without changing.
    pub(super) fn into_repr(self, repr: Repr) -> TokenStream {
        if self.repr == repr {
            return self.code;
        }
        match repr {
            Repr::Obj => self.into_object(),
            Repr::Int => {
                let object = self.into_object();
                quote!(Int::from(#object))
            }
            Repr::Float => {
                let object = self.into_object();
                quote!(Float::Obj(#object))
            }
            Repr::Bool => unreachable!("only `bool` values are held as `bool`"),
        }
    }

    /// The value's truth, as a Rust `bool` expression that may return an
    /// error, placed at `site`, with `?`.
    pub(super) fn truth(self, site: Check) -> TokenStream {
        let code = self.code;
        match self.repr {
            Repr::Bool => code,
            Repr::Int | Repr::Float => site.on(&quote!((#code).truthy())),
            Repr::Obj => site.on(&quote!((#code).is_truthy())),
        }
    }
}

/// What ty proves about a value, as far as native code uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    Bool,
    Int,
    /// `float`, which also admits `int`.
    Float,
    /// `list`, which also admits its subclasses.
    List,
    /// `dict`, which also admits its subclasses.
    Dict,
    Object,
}

impl Shape {
    /// Whether arithmetic treats the value as an `int`.
    pub(super) fn integral(self) -> bool {
        matches!(self, Self::Bool | Self::Int)
    }

    /// The holding for a value of this shape that comes from Python, such
    /// as an argument: a `bool` stays an object, which any value can be.
    pub(super) fn incoming(self) -> Repr {
        match self {
            Self::Int => Repr::Int,
            Self::Float => Repr::Float,
            Self::Bool | Self::List | Self::Dict | Self::Object => Repr::Obj,
        }
    }
}

/// The shape of values of `ty`, or `None` if ty cannot prove their type.
pub(super) fn shape<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> Option<Shape> {
    if rust_type::contains_dynamic(db, ty) {
        return None;
    }
    if matches!(ty, Type::Never) {
        return Some(Shape::Object);
    }
    let instance = |class: KnownClass| class.to_instance(db, environment);
    let int = instance(KnownClass::Int);
    let float = instance(KnownClass::Float);
    Some(
        if ty.is_assignable_to(db, environment, instance(KnownClass::Bool)) {
            Shape::Bool
        } else if ty.is_assignable_to(db, environment, int) {
            Shape::Int
        } else if ty.is_assignable_to(db, environment, float)
            || ty.is_assignable_to(
                db,
                environment,
                UnionType::from_elements(db, environment, [int, float]),
            )
        {
            Shape::Float
        } else if ty.is_assignable_to(db, environment, instance(KnownClass::List)) {
            Shape::List
        } else if ty.is_assignable_to(db, environment, instance(KnownClass::Dict)) {
            Shape::Dict
        } else {
            Shape::Object
        },
    )
}
