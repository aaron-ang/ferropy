//! Frontend conversions between `ruff_text_size` and `ferropy_hir::span`.

use ruff_db::files::FileRange;
use ruff_python_ast::{
    Alias, Expr, ExprAttribute, ExprName, Identifier, Stmt, StmtClassDef, StmtFunctionDef,
};
use ruff_text_size::{Ranged, TextRange, TextSize};

use ferropy_hir::handles::{
    AliasHandle, AnnAssignHandle, AssertHandle, AssignHandle, AttrHandle, AugAssignHandle,
    AwaitHandle, BinOpHandle, BoolOpHandle, BytesHandle, CallHandle, ClassDefHandle, CompareHandle,
    ComprehensionHandle, DecoratorHandle, DictCompHandle, DictHandle, ExceptHandlerHandle,
    ExprHandle, ForHandle, FunctionDefHandle, GeneratorHandle, IfExpHandle, IfHandle,
    ImportFromHandle, ImportHandle, KeywordHandle, LambdaHandle, ListCompHandle, ListHandle,
    MatchClassHandle, MatchHandle, MatchMapHandle, MatchOrHandle, MatchSeqHandle, NameHandle,
    NamedExprHandle, ParamWithDefaultHandle, ParameterHandle, PatternHandle, RaiseHandle,
    SetCompHandle, SetHandle, StarredHandle, StmtHandle, StmtSliceHandle, StringHandle,
    SubscriptHandle, TryHandle, TupleHandle, UnaryOpHandle, WhileHandle, WithHandle,
    WithItemHandle, YieldFromHandle, YieldHandle,
};
pub(crate) use ferropy_hir::span::{Offset, Span};

use super::nodes::{
    AliasNode, AssertNode, AssignNode, AttrNode, AugAssignNode, BoolOpNode, CallNode, ClassDefNode,
    ComprehensionNode, DecoratorNode, DictCompNode, ExceptHandlerNode, ExprNode, FunctionDefNode,
    GeneratorNode, ImportFromNode, KeywordNode, LambdaNode, ListCompNode, NameNode, NamedExprNode,
    OwnedNameNode, ParamWithDefaultNode, ParameterNode, PatternNode, RaiseNode, SetCompNode,
    StarredNode, StmtNode, SubscriptNode, TryNode, WhileNode, WithNode,
};

/// Conversions between [`Offset`] and `ruff_text_size::TextSize`.
pub(crate) trait OffsetExt: Sized {
    fn from_text_size(size: TextSize) -> Self;
    fn into_text_size(self) -> TextSize;
}

impl OffsetExt for Offset {
    fn from_text_size(size: TextSize) -> Self {
        Self::new(size.into())
    }

    fn into_text_size(self) -> TextSize {
        TextSize::from(self.to_u32())
    }
}

/// Conversions between [`Span`] and `ruff_text_size::TextRange`.
pub(crate) trait SpanExt: Sized {
    fn from_text_range(range: TextRange) -> Self;
    fn into_text_range(self) -> TextRange;
}

impl SpanExt for Span {
    fn from_text_range(range: TextRange) -> Self {
        Self::new(
            Offset::from_text_size(range.start()),
            Offset::from_text_size(range.end()),
        )
    }

    fn into_text_range(self) -> TextRange {
        TextRange::new(self.start().into_text_size(), self.end().into_text_size())
    }
}

/// Source-span access for HIR nodes, spans, and syntax nodes inside `ferropy`.
pub(crate) trait Spanned {
    fn span(&self) -> Span;

    fn range(&self) -> Span {
        self.span()
    }

    fn start(&self) -> Offset {
        self.span().start()
    }

    #[allow(dead_code)]
    fn end(&self) -> Offset {
        self.span().end()
    }
}

impl Spanned for Span {
    fn span(&self) -> Span {
        *self
    }
}

impl<T: Spanned + ?Sized> Spanned for &T {
    fn span(&self) -> Span {
        (**self).span()
    }
}

macro_rules! impl_spanned_ranged {
    ($($ty:ty),* $(,)?) => {
        $(
            impl Spanned for $ty {
                fn span(&self) -> Span {
                    Span::from_text_range(Ranged::range(self))
                }
            }
        )*
    };
}

impl_spanned_ranged!(
    Alias,
    FileRange,
    Identifier,
    Expr,
    ExprName,
    ExprAttribute,
    Stmt,
    StmtClassDef,
    StmtFunctionDef,
    ExprNode<'_>,
    OwnedNameNode,
    NameNode<'_>,
    AttrNode<'_>,
    CallNode<'_>,
    StarredNode<'_>,
    LambdaNode<'_>,
    FunctionDefNode<'_>,
    ParameterNode<'_>,
    ParamWithDefaultNode<'_>,
    KeywordNode<'_>,
    ComprehensionNode<'_>,
    ListCompNode<'_>,
    SetCompNode<'_>,
    DictCompNode<'_>,
    GeneratorNode<'_>,
    PatternNode<'_>,
    ImportFromNode<'_>,
    AliasNode<'_>,
    RaiseNode<'_>,
    AssertNode<'_>,
    TryNode<'_>,
    WithNode<'_>,
    DecoratorNode<'_>,
    ExceptHandlerNode<'_>,
    ClassDefNode<'_>,
    NamedExprNode<'_>,
    BoolOpNode<'_>,
    SubscriptNode<'_>,
    AssignNode<'_>,
    AugAssignNode<'_>,
    WhileNode<'_>,
    StmtNode<'_>,
);

macro_rules! impl_spanned_handle {
    ($($ty:ty),* $(,)?) => {
        $(
            impl Spanned for $ty {
                fn span(&self) -> Span {
                    ferropy_hir::span::Spanned::span(self)
                }
            }
        )*
    };
}

impl_spanned_handle!(
    ExprHandle,
    NameHandle,
    AttrHandle,
    CallHandle,
    StarredHandle,
    LambdaHandle,
    FunctionDefHandle,
    ParameterHandle,
    ParamWithDefaultHandle,
    KeywordHandle,
    ComprehensionHandle,
    ListCompHandle,
    SetCompHandle,
    DictCompHandle,
    GeneratorHandle,
    ForHandle,
    WhileHandle,
    StmtSliceHandle,
    PatternHandle,
    MatchSeqHandle,
    MatchMapHandle,
    MatchClassHandle,
    MatchOrHandle,
    ImportFromHandle,
    AliasHandle,
    RaiseHandle,
    AssertHandle,
    TryHandle,
    WithHandle,
    WithItemHandle,
    DecoratorHandle,
    ImportHandle,
    ExceptHandlerHandle,
    ClassDefHandle,
    NamedExprHandle,
    BoolOpHandle,
    SubscriptHandle,
    AssignHandle,
    AugAssignHandle,
    AnnAssignHandle,
    IfHandle,
    MatchHandle,
    StmtHandle,
    UnaryOpHandle,
    BinOpHandle,
    CompareHandle,
    IfExpHandle,
    ListHandle,
    TupleHandle,
    SetHandle,
    DictHandle,
    AwaitHandle,
    YieldHandle,
    YieldFromHandle,
    StringHandle,
    BytesHandle,
);
