//! Frontend-independent, arena-backed expression HIR (`HirExprNode`, `HirExpr`, `ExprId`).

use la_arena::Idx;

use crate::handles::{
    AttrHandle, AwaitHandle, BinOpHandle, BoolOpHandle, BytesHandle, CallHandle, CompareHandle,
    DictCompHandle, DictHandle, ExprHandle, GeneratorHandle, IfExpHandle, LambdaHandle,
    ListCompHandle, ListHandle, NameHandle, NamedExprHandle, SetCompHandle, SetHandle,
    StarredHandle, StringHandle, SubscriptHandle, TupleHandle, UnaryOpHandle, YieldFromHandle,
    YieldHandle,
};
use crate::ops::{HirBoolOp, HirCmpOp, HirOperator, HirUnaryOp};
use crate::rust_type::RustType;
use crate::span::Span;

/// Typed index into a [`HirBody`](crate::body::HirBody) expression arena.
pub type ExprId = Idx<HirExprNode>;

/// A lowered expression node stored in a `la_arena::Arena`.
#[derive(Clone, Debug)]
pub struct HirExprNode {
    pub range: Span,
    pub ty: Option<RustType>,
    pub kind: HirExpr,
    pub ast: ExprHandle,
}

/// Conversion flag on an f-string interpolation field (`!s`, `!r`, `!a`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirConversion {
    None,
    Str,
    Repr,
    Ascii,
}

/// Singleton literal in a `match` pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirSingleton {
    None,
    True,
    False,
}

/// Lowered Python numeric literal value.
#[derive(Clone, Debug, PartialEq)]
pub enum HirNumber {
    Int { value: Option<i64>, text: String },
    Float(f64),
    Complex { real: f64, imag: f64 },
}

/// One lowered part of an f-string or its format specification.
#[derive(Clone, Debug)]
pub enum HirFStringPart {
    Literal(String),
    Field {
        expr: ExprId,
        debug_text: Option<String>,
        conversion: HirConversion,
        format_spec: Option<Vec<HirFStringPart>>,
    },
}

/// Recursive expression kinds lowered into [`HirExprNode`].
#[derive(Clone, Debug)]
pub enum HirExpr {
    Name {
        id: String,
        raw: NameHandle,
    },
    Number(HirNumber),
    String(StringHandle),
    Bytes(BytesHandle),
    Bool(bool),
    None,
    Ellipsis,
    UnaryOp {
        op: HirUnaryOp,
        operand: ExprId,
        raw: UnaryOpHandle,
    },
    BinOp {
        left: ExprId,
        op: HirOperator,
        right: ExprId,
        raw: BinOpHandle,
    },
    BoolOp {
        op: HirBoolOp,
        values: Vec<ExprId>,
        raw: BoolOpHandle,
    },
    Compare {
        ops: Vec<HirCmpOp>,
        operands: Vec<ExprId>,
        raw: CompareHandle,
    },
    IfExp {
        test: ExprId,
        body: ExprId,
        orelse: ExprId,
        raw: IfExpHandle,
    },
    Named {
        target: ExprId,
        value: ExprId,
        raw: NamedExprHandle,
    },
    List {
        elts: Vec<ExprId>,
        raw: ListHandle,
    },
    Tuple {
        elts: Vec<ExprId>,
        raw: TupleHandle,
    },
    Set {
        elts: Vec<ExprId>,
        raw: SetHandle,
    },
    Dict {
        items: Vec<(Option<ExprId>, ExprId)>,
        raw: DictHandle,
    },
    Subscript {
        value: ExprId,
        slice: ExprId,
        raw: SubscriptHandle,
    },
    Slice {
        lower: Option<ExprId>,
        upper: Option<ExprId>,
        step: Option<ExprId>,
    },
    Attribute {
        value: ExprId,
        attr: String,
        raw: AttrHandle,
    },
    Call {
        func: ExprId,
        args: Vec<ExprId>,
        keywords: Vec<ExprId>,
        raw: CallHandle,
    },
    Lambda {
        body: ExprId,
        raw: LambdaHandle,
    },
    Await {
        value: ExprId,
        raw: AwaitHandle,
    },
    Yield {
        value: Option<ExprId>,
        raw: YieldHandle,
    },
    YieldFrom {
        value: ExprId,
        raw: YieldFromHandle,
    },
    FString {
        parts: Vec<HirFStringPart>,
    },
    Starred {
        value: ExprId,
        raw: StarredHandle,
    },
    ListComp {
        elt: ExprId,
        raw: ListCompHandle,
    },
    SetComp {
        elt: ExprId,
        raw: SetCompHandle,
    },
    DictComp {
        key: Option<ExprId>,
        value: ExprId,
        raw: DictCompHandle,
    },
    GeneratorExp {
        elt: ExprId,
        raw: GeneratorHandle,
    },
    Unsupported,
}

impl HirExpr {
    /// Whether this expression is a scalar literal that needs no ownership wrapper.
    #[must_use]
    pub fn is_literal(&self) -> bool {
        matches!(
            self,
            Self::Number(_) | Self::Bool(_) | Self::String(_) | Self::Bytes(_) | Self::None
        )
    }

    /// Whether this expression allocates a fresh container value.
    #[must_use]
    pub fn is_allocation(&self) -> bool {
        matches!(
            self,
            Self::List { .. } | Self::Dict { .. } | Self::Tuple { .. }
        )
    }
}
