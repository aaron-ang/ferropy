//! The special methods that the emitter and the runtime handle by name.

use strum::{Display, EnumIter, EnumString, IntoStaticStr};

/// A special method that the program can define.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display, EnumString, EnumIter, IntoStaticStr)]
pub(crate) enum Dunder {
    #[strum(serialize = "__new__")]
    New,
    #[strum(serialize = "__init__")]
    Init,
    #[strum(serialize = "__post_init__")]
    PostInit,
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
    #[strum(serialize = "__ne__")]
    Ne,
    #[strum(serialize = "__lt__")]
    Lt,
    #[strum(serialize = "__le__")]
    Le,
    #[strum(serialize = "__gt__")]
    Gt,
    #[strum(serialize = "__ge__")]
    Ge,
    #[strum(serialize = "__add__")]
    Add,
    #[strum(serialize = "__sub__")]
    Sub,
    #[strum(serialize = "__mul__")]
    Mul,
    #[strum(serialize = "__matmul__")]
    MatMul,
    #[strum(serialize = "__truediv__")]
    TrueDiv,
    #[strum(serialize = "__floordiv__")]
    FloorDiv,
    #[strum(serialize = "__mod__")]
    Mod,
    #[strum(serialize = "__pow__")]
    Pow,
    #[strum(serialize = "__lshift__")]
    LShift,
    #[strum(serialize = "__rshift__")]
    RShift,
    #[strum(serialize = "__and__")]
    BitAnd,
    #[strum(serialize = "__xor__")]
    BitXor,
    #[strum(serialize = "__or__")]
    BitOr,
    #[strum(serialize = "__radd__")]
    RAdd,
    #[strum(serialize = "__rsub__")]
    RSub,
    #[strum(serialize = "__rmul__")]
    RMul,
    #[strum(serialize = "__rmatmul__")]
    RMatMul,
    #[strum(serialize = "__rtruediv__")]
    RTrueDiv,
    #[strum(serialize = "__rfloordiv__")]
    RFloorDiv,
    #[strum(serialize = "__rmod__")]
    RMod,
    #[strum(serialize = "__rpow__")]
    RPow,
    #[strum(serialize = "__rlshift__")]
    RLShift,
    #[strum(serialize = "__rrshift__")]
    RRShift,
    #[strum(serialize = "__rand__")]
    RBitAnd,
    #[strum(serialize = "__rxor__")]
    RBitXor,
    #[strum(serialize = "__ror__")]
    RBitOr,
    #[strum(serialize = "__iadd__")]
    IAdd,
    #[strum(serialize = "__isub__")]
    ISub,
    #[strum(serialize = "__imul__")]
    IMul,
    #[strum(serialize = "__imatmul__")]
    IMatMul,
    #[strum(serialize = "__itruediv__")]
    ITrueDiv,
    #[strum(serialize = "__ifloordiv__")]
    IFloorDiv,
    #[strum(serialize = "__imod__")]
    IMod,
    #[strum(serialize = "__ipow__")]
    IPow,
    #[strum(serialize = "__ilshift__")]
    ILShift,
    #[strum(serialize = "__irshift__")]
    IRShift,
    #[strum(serialize = "__iand__")]
    IBitAnd,
    #[strum(serialize = "__ixor__")]
    IBitXor,
    #[strum(serialize = "__ior__")]
    IBitOr,
    #[strum(serialize = "__neg__")]
    Neg,
    #[strum(serialize = "__pos__")]
    Pos,
    #[strum(serialize = "__invert__")]
    Invert,
    #[strum(serialize = "__abs__")]
    Abs,
    #[strum(serialize = "__bool__")]
    Bool,
    #[strum(serialize = "__len__")]
    Len,
    #[strum(serialize = "__index__")]
    Index,
    #[strum(serialize = "__int__")]
    Int,
    #[strum(serialize = "__float__")]
    Float,
    #[strum(serialize = "__floor__")]
    Floor,
    #[strum(serialize = "__ceil__")]
    Ceil,
    #[strum(serialize = "__trunc__")]
    Trunc,
    #[strum(serialize = "__round__")]
    Round,
    #[strum(serialize = "__format__")]
    Format,
    #[strum(serialize = "__contains__")]
    Contains,
    #[strum(serialize = "__getitem__")]
    GetItem,
    #[strum(serialize = "__setitem__")]
    SetItem,
    #[strum(serialize = "__delitem__")]
    DelItem,
    #[strum(serialize = "__iter__")]
    Iter,
    #[strum(serialize = "__next__")]
    Next,
    #[strum(serialize = "__reversed__")]
    Reversed,
    #[strum(serialize = "__call__")]
    Call,
    #[strum(serialize = "__enter__")]
    Enter,
    #[strum(serialize = "__exit__")]
    Exit,
    #[strum(serialize = "__aenter__")]
    AEnter,
    #[strum(serialize = "__aexit__")]
    AExit,
    #[strum(serialize = "__aiter__")]
    AIter,
    #[strum(serialize = "__anext__")]
    ANext,
    #[strum(serialize = "__await__")]
    Await,
    #[strum(serialize = "__init_subclass__")]
    InitSubclass,
    #[strum(serialize = "__set_name__")]
    SetName,
    #[strum(serialize = "__get__")]
    Get,
    #[strum(serialize = "__set__")]
    Set,
    #[strum(serialize = "__delete__")]
    Delete,
}

/// What a method does, which the predicates of [`Dunder`] answer for.
#[derive(Clone, Copy)]
enum Kind {
    /// `__init__`, and `__post_init__`, which the `__init__` of a dataclass
    /// calls.
    Init,
    Del,
    /// `__repr__` and `__str__`, which convert an object to text.
    Text,
    /// `__eq__` and `__ne__`, which the runtime calls and which can return
    /// `NotImplemented`.
    Eq,
    Hash,
    /// `__lt__`, `__le__`, `__gt__` and `__ge__`, which can return
    /// `NotImplemented`.
    Ordering,
    /// A method of a binary operator, which can return `NotImplemented`.
    Binary,
    /// A method of an augmented assignment, which can return `NotImplemented`.
    InPlace,
    /// A method that a unary operator or `abs` calls, which takes no other operand.
    Unary,
    /// `__bool__` and `__len__`, which the runtime calls to test an object's truth,
    /// and which the emitter calls for `len` and `bool`.
    Truth,
    /// `__contains__`, which the `in` operator calls with the needle.
    Contains,
    /// `__getitem__`, `__setitem__` and `__delitem__`, which an item access
    /// calls with the key, and `__setitem__` also with the value. The runtime
    /// calls `__getitem__` to iterate over a sequence.
    Item,
    /// `__index__`, which an index, a slice bound or a repeat count calls to
    /// take an object as an integer.
    Index,
    /// `__int__`, `__float__`, `__floor__`, `__ceil__` and `__trunc__`, which
    /// `int()`, `float()` and the functions of `math` call on an object.
    Convert,
    /// `__round__`, which `round()` calls with the optional number of digits.
    Round,
    /// `__format__`, which an f-string field and `format()` call with the spec,
    /// and which the runtime calls for an object it formats.
    Format,
    /// `__iter__`, `__next__` and `__reversed__`, which a loop, a conversion,
    /// `reversed` or the runtime calls to take the items of an object.
    Iteration,
    /// `__call__`, which a call of an object calls with the arguments of the call.
    Call,
    /// `__enter__` and `__exit__`, which a `with` statement calls, their
    /// `async` counterparts, `__aiter__` and `__anext__`, which an `async for`
    /// loop calls, and `__await__`, which an `await` calls.
    Context,
    /// `__init_subclass__`, which a class statement calls on the parent of the
    /// new class, and `__set_name__`, which it calls on the values that the body
    /// binds.
    Definition,
    /// `__get__`, `__set__` and `__delete__`, which the descriptor protocol
    /// calls on a class attribute.
    Descriptor,
}

impl Dunder {
    /// Python name of this special method (e.g. `"__init__"`).
    pub(crate) fn as_str(self) -> &'static str {
        self.into()
    }

    fn kind(self) -> Kind {
        match self {
            Self::Init | Self::PostInit => Kind::Init,
            Self::Del => Kind::Del,
            Self::Repr | Self::Str => Kind::Text,
            Self::Eq | Self::Ne => Kind::Eq,
            Self::Hash => Kind::Hash,
            Self::Lt | Self::Le | Self::Gt | Self::Ge => Kind::Ordering,
            Self::Add
            | Self::Sub
            | Self::Mul
            | Self::MatMul
            | Self::TrueDiv
            | Self::FloorDiv
            | Self::Mod
            | Self::Pow
            | Self::LShift
            | Self::RShift
            | Self::BitAnd
            | Self::BitXor
            | Self::BitOr
            | Self::RAdd
            | Self::RSub
            | Self::RMul
            | Self::RMatMul
            | Self::RTrueDiv
            | Self::RFloorDiv
            | Self::RMod
            | Self::RPow
            | Self::RLShift
            | Self::RRShift
            | Self::RBitAnd
            | Self::RBitXor
            | Self::RBitOr => Kind::Binary,
            Self::IAdd
            | Self::ISub
            | Self::IMul
            | Self::IMatMul
            | Self::ITrueDiv
            | Self::IFloorDiv
            | Self::IMod
            | Self::IPow
            | Self::ILShift
            | Self::IRShift
            | Self::IBitAnd
            | Self::IBitXor
            | Self::IBitOr => Kind::InPlace,
            Self::Neg | Self::Pos | Self::Invert | Self::Abs => Kind::Unary,
            Self::Bool | Self::Len => Kind::Truth,
            Self::Contains => Kind::Contains,
            Self::Index => Kind::Index,
            Self::Int | Self::Float | Self::Floor | Self::Ceil | Self::Trunc => Kind::Convert,
            Self::Round => Kind::Round,
            Self::Format => Kind::Format,
            Self::GetItem | Self::SetItem | Self::DelItem => Kind::Item,
            Self::Iter | Self::Next | Self::Reversed => Kind::Iteration,
            Self::Call => Kind::Call,
            Self::Enter
            | Self::Exit
            | Self::AEnter
            | Self::AExit
            | Self::AIter
            | Self::ANext
            | Self::Await => Kind::Context,
            Self::New | Self::InitSubclass | Self::SetName => Kind::Definition,
            Self::Get | Self::Set | Self::Delete => Kind::Descriptor,
        }
    }

    /// Report whether the method converts an object to text.
    pub(crate) fn converts_to_text(self) -> bool {
        match self.kind() {
            Kind::Text => true,
            Kind::Init
            | Kind::Del
            | Kind::Eq
            | Kind::Hash
            | Kind::Ordering
            | Kind::Binary
            | Kind::InPlace
            | Kind::Unary
            | Kind::Truth
            | Kind::Contains
            | Kind::Item
            | Kind::Index
            | Kind::Convert
            | Kind::Round
            | Kind::Format
            | Kind::Iteration
            | Kind::Call
            | Kind::Context
            | Kind::Definition
            | Kind::Descriptor => false,
        }
    }

    /// Report whether the method can return `NotImplemented`, so that Python
    /// then tries the other operand or the reflected method.
    pub(crate) fn can_defer(self) -> bool {
        match self.kind() {
            Kind::Eq | Kind::Ordering | Kind::Binary | Kind::InPlace => true,
            Kind::Init
            | Kind::Del
            | Kind::Text
            | Kind::Hash
            | Kind::Unary
            | Kind::Truth
            | Kind::Contains
            | Kind::Item
            | Kind::Index
            | Kind::Convert
            | Kind::Round
            | Kind::Format
            | Kind::Iteration
            | Kind::Call
            | Kind::Context
            | Kind::Definition
            | Kind::Descriptor => false,
        }
    }

    /// Report whether the runtime calls the method on an object.
    pub(crate) fn called_by_runtime(self) -> bool {
        match self.kind() {
            Kind::Item => self == Self::GetItem,
            Kind::Context => matches!(self, Self::Await | Self::AIter | Self::ANext),
            Kind::Del
            | Kind::Text
            | Kind::Eq
            | Kind::Hash
            | Kind::Ordering
            | Kind::Truth
            | Kind::Index
            | Kind::Convert
            | Kind::Format
            | Kind::Iteration => true,
            Kind::Init
            | Kind::Binary
            | Kind::InPlace
            | Kind::Unary
            | Kind::Contains
            | Kind::Round
            | Kind::Call
            | Kind::Definition
            | Kind::Descriptor => false,
        }
    }

    /// Report whether a `with` statement calls the method to leave its body.
    pub(crate) fn exits(self) -> bool {
        matches!(self, Self::Exit | Self::AExit)
    }

    /// Report whether Python awaits the result of the method.
    pub(crate) fn awaited(self) -> bool {
        matches!(self, Self::AEnter | Self::AExit | Self::ANext)
    }

    /// The methods that a `with` or, if `is_async`, an `async with` statement
    /// calls to enter and to leave its body.
    pub(crate) fn managers(is_async: bool) -> (Self, Self) {
        if is_async {
            (Self::AEnter, Self::AExit)
        } else {
            (Self::Enter, Self::Exit)
        }
    }

    /// The methods that a `for` or, if `is_async`, an `async for` loop calls to
    /// start a pass and to take each item.
    pub(crate) fn iterators(is_async: bool) -> (Self, Self) {
        if is_async {
            (Self::AIter, Self::ANext)
        } else {
            (Self::Iter, Self::Next)
        }
    }

    /// The number of positional parameters that Python passes to the method,
    /// or `None` when the call site decides.
    pub(crate) fn positional_parameters(self) -> Option<usize> {
        if matches!(self, Self::SetItem | Self::SetName | Self::Set) {
            return Some(3);
        }
        if matches!(self, Self::Delete) {
            return Some(2);
        }
        if self.exits() {
            return Some(4);
        }
        match self.kind() {
            Kind::Init | Kind::Round | Kind::Call | Kind::Definition | Kind::Descriptor => None,
            Kind::Del
            | Kind::Text
            | Kind::Hash
            | Kind::Unary
            | Kind::Truth
            | Kind::Index
            | Kind::Convert
            | Kind::Iteration
            | Kind::Context => Some(1),
            Kind::Eq
            | Kind::Ordering
            | Kind::Binary
            | Kind::InPlace
            | Kind::Contains
            | Kind::Item
            | Kind::Format => Some(2),
        }
    }
}
