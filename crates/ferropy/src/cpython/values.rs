use std::cell::Cell;
use std::rc::Rc;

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
    /// `list::Numbers`: a list that a local builds from a display and holds
    /// natively, with items held as the item.
    List(Item),
}

/// How a natively held list holds its items: as `Int`s or `Float`s, either
/// of which holds any object too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Int,
    Float,
}

impl Item {
    pub(super) fn repr(self) -> Repr {
        match self {
            Self::Int => Repr::Int,
            Self::Float => Repr::Float,
        }
    }
}

impl Repr {
    /// The holding for a variable that stores values of both holdings.
    /// Only values that are all `Bool` stay Rust `bool`s, since a `bool`
    /// cannot hold any other object, while `Int` and `Float` hold any.
    pub(super) fn join(self, other: Self) -> Self {
        match (self, other) {
            _ if self == other => self,
            (Self::Obj | Self::List(_), _) | (_, Self::Obj | Self::List(_)) => Self::Obj,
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
            Self::List(item) => {
                let item = item.repr().rust();
                quote!(list::Numbers<'py, #item>)
            }
        }
    }
}

/// Generated code for a value, and how it holds the value.
#[derive(Clone)]
pub(super) struct Value {
    pub(super) code: TokenStream,
    pub(super) repr: Repr,
    // For a native number that a variable holds, code that boxes the
    // variable's value in place and gives that object, so every use of the
    // value as an object is the same object.
    share: Option<TokenStream>,
    // Whether `share` reads a place that code run between evaluating the
    // value and using it may change, such as a list's item.
    volatile: bool,
    // Set once code uses the value as an object, which shares it.
    escapes: Option<Rc<Cell<bool>>>,
    // How an operation that may call Python code with the value shares it
    // with where it came from.
    reshare: Option<Reshare>,
}

/// How a native operand gives up its native value for the object it shares
/// with where it came from, once an operation may call Python code with it.
#[derive(Clone)]
pub(super) struct Reshare {
    /// The local that the operand comes from. Rebinding it before the
    /// operation runs leaves the operand the only holder of its value, so
    /// a new object serves.
    pub(super) local: String,
    // Code that boxes the local's value in place and gives that object.
    share: TokenStream,
}

impl Reshare {
    /// The operand read from the local `local`, which `share` boxes in
    /// place.
    pub(super) fn local(local: &str, share: TokenStream) -> Self {
        Self {
            local: local.to_owned(),
            share,
        }
    }

    // A statement that makes the mutable binding `operand` the object.
    fn statement(&self, operand: &TokenStream) -> TokenStream {
        let share = &self.share;
        quote!(#operand = (#share).into();)
    }
}

impl Value {
    pub(super) fn new(code: TokenStream, repr: Repr) -> Self {
        Self {
            code,
            repr,
            share: None,
            volatile: false,
            escapes: None,
            reshare: None,
        }
    }

    /// A value that a variable holds, which `share` gives as an object
    /// that every use shares.
    pub(super) fn held(code: TokenStream, repr: Repr, share: TokenStream) -> Self {
        let share = matches!(repr, Repr::Int | Repr::Float | Repr::List(_)).then_some(share);
        Self {
            share,
            ..Self::new(code, repr)
        }
    }

    /// An item of a list that a variable holds natively, which `share`
    /// boxes in place in the list. `share` evaluates the item again, so it
    /// runs in place of `code`, never after it.
    pub(super) fn item(code: TokenStream, repr: Repr, share: TokenStream) -> Self {
        Self {
            volatile: true,
            ..Self::held(code, repr, share)
        }
    }

    /// Whether a variable holds the value, so that uses share its object.
    pub(super) fn is_held(&self) -> bool {
        self.share.is_some()
    }

    /// The same value, which sets `escapes` once code uses it as an object.
    pub(super) fn escaping(self, escapes: Rc<Cell<bool>>) -> Self {
        Self {
            escapes: Some(escapes),
            ..self
        }
    }

    /// The same value, which `reshare` shares when an operation may call
    /// Python code with it.
    pub(super) fn resharing(self, reshare: Reshare) -> Self {
        Self {
            reshare: Some(reshare),
            ..self
        }
    }

    /// The same value, unless code that `binds` says rebinds its local runs
    /// before the operation does: then the value is no longer the local's.
    pub(super) fn rebinding(mut self, binds: impl Fn(&str) -> bool) -> Self {
        if self
            .reshare
            .as_ref()
            .is_some_and(|reshare| binds(&reshare.local))
        {
            self.reshare = None;
        }
        self
    }

    pub(super) fn object(code: TokenStream) -> Self {
        Self::new(code, Repr::Obj)
    }

    /// The same value, read from the temporary that `code` names. Nothing
    /// can rebind a variable while its value sits in a temporary, so the
    /// value still shares the variable's object.
    pub(super) fn bound_to(&self, code: TokenStream) -> Self {
        if self.volatile {
            return Self {
                reshare: self.reshare.clone(),
                ..Self::new(code, self.repr)
            };
        }
        Self {
            code,
            ..self.clone()
        }
    }

    /// Code that evaluates the value into the temporary `name`, and the
    /// value read from it. A list's item that its consumer uses as an
    /// object, as `object` says, is shared before it is bound, since the
    /// list may change before the consumer runs.
    pub(super) fn into_temporary(self, name: TokenStream, object: bool) -> (TokenStream, Self) {
        if self.volatile && object {
            let repr = self.repr;
            return (self.into_shared(), Self::new(name, repr));
        }
        let value = self.bound_to(name);
        (self.code, value)
    }

    // The code that shares the value's object, if a variable holds it.
    fn take_share(&mut self) -> Option<TokenStream> {
        let share = self.share.take()?;
        if let Some(escapes) = &self.escapes {
            escapes.set(true);
        }
        Some(share)
    }

    /// The value, as an object if it is a list that a variable holds
    /// natively: only the variable holds that list natively, so binding it
    /// anywhere else shares it.
    pub(super) fn unheld_list(self) -> Self {
        if matches!(self.repr, Repr::List(_)) && self.share.is_some() {
            return Self::object(self.into_object());
        }
        self
    }

    /// The value as an object. A native number that a variable holds is
    /// boxed in place, so later uses share the object; any other native
    /// number becomes a new object, as `CPython`'s computed results do.
    pub(super) fn into_object(mut self) -> TokenStream {
        if let Some(share) = self.take_share() {
            return share;
        }
        let code = self.code;
        match self.repr {
            Repr::Bool => quote!(PyBool::new(py, #code).to_owned().into_any()),
            Repr::Int | Repr::Float | Repr::List(_) => quote!((#code).into_object(py)),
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
            Repr::List(_) => unreachable!("only displays are held as native lists"),
        }
    }

    /// The value held as `repr` in another variable. A native number that a
    /// variable holds is boxed in place first, so both variables name one
    /// object, as in `CPython`.
    pub(super) fn into_binding(mut self, repr: Repr) -> TokenStream {
        if self.share.is_some() && self.repr == repr {
            match repr {
                Repr::Int => {
                    let share = self.take_share();
                    return quote!(Int::from(#share));
                }
                Repr::Float => {
                    let share = self.take_share();
                    return quote!(Float::Obj(#share));
                }
                _ => {}
            }
        }
        self.into_repr(repr)
    }

    /// The value in its own representation, with a native number boxed
    /// once so that every name it is bound to shares the object.
    pub(super) fn into_shared(self) -> TokenStream {
        match self.repr {
            Repr::Int => {
                let object = self.into_object();
                quote!(Int::from(#object))
            }
            Repr::Float => {
                let object = self.into_object();
                quote!(Float::Obj(#object))
            }
            repr => self.into_repr(repr),
        }
    }

    /// The value's truth, as a Rust `bool` expression that may return an
    /// error, placed at `site`, with `?`.
    pub(super) fn truth(self, site: Check) -> TokenStream {
        let code = self.code;
        match self.repr {
            Repr::Bool => code,
            Repr::Int | Repr::Float | Repr::List(_) => site.on(&quote!((#code).truthy())),
            Repr::Obj => site.on(&quote!((#code).is_truthy())),
        }
    }
}

/// The code of the native operation that `op` gives on two operands, with
/// `left` and `right` held as `reprs`. If either operand is not an exact
/// number, the operation may call Python code with the other, so an
/// operand that a local or a list holds natively is first boxed where it
/// is held, as `CPython` passes the object it holds.
pub(super) fn native_op(
    left: Value,
    right: Value,
    (left_repr, right_repr): (Repr, Repr),
    op: impl FnOnce(&TokenStream, &TokenStream) -> TokenStream,
) -> TokenStream {
    let take = |value: Value, repr: Repr| {
        if value.repr == repr {
            (value.code, value.reshare)
        } else {
            (value.into_repr(repr), None)
        }
    };
    let ((a, left_reshare), (b, right_reshare)) = (take(left, left_repr), take(right, right_repr));
    if left_reshare.is_none() && right_reshare.is_none() {
        return op(&a, &b);
    }
    let (x, y) = (quote!(left_operand), quote!(right_operand));
    let binding = |name: &TokenStream, reshare: &Option<Reshare>| match reshare {
        Some(_) => quote!(mut #name),
        None => name.clone(),
    };
    let (x_binding, y_binding) = (binding(&x, &left_reshare), binding(&y, &right_reshare));
    let left_reshare = left_reshare.map(|reshare| reshare.statement(&x));
    let right_reshare = right_reshare.map(|reshare| reshare.statement(&y));
    let code = op(&x, &y);
    quote!({
        let #x_binding = #a;
        let #y_binding = #b;
        if !(#x.exact() && #y.exact()) {
            #left_reshare
            #right_reshare
        }
        #code
    })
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
