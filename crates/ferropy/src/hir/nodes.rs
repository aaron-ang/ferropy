//! Thin typed AST node wrappers used internally by `hir::resolve`.

use ruff_python_ast::{
    Alias, Comprehension, Decorator, ExceptHandlerExceptHandler, Expr, ExprAttribute, ExprCall,
    ExprLambda, ExprName, Number, ParameterWithDefault, Pattern, PatternMatchClass, Stmt,
    StmtAssert, StmtFunctionDef, StmtImportFrom, StmtTry, StmtWith,
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::Type;

pub(crate) use ferropy_hir::expr::HirNumber;

use crate::analysis::{Model, aliases::InferredType};

/// Handle to a Python expression node.
#[derive(Clone, Copy)]
pub(crate) struct ExprNode<'a>(pub(in crate::hir) &'a Expr);

/// Handle to a Python name expression node.
#[derive(Clone, Copy)]
pub(crate) struct NameNode<'a>(pub(in crate::hir) &'a ExprName);

/// Handle to a Python attribute expression node.
#[derive(Clone, Copy)]
pub(crate) struct AttrNode<'a>(pub(in crate::hir) &'a ExprAttribute);

/// Handle to a Python call expression node.
#[derive(Clone, Copy)]
pub(crate) struct CallNode<'a>(pub(in crate::hir) &'a ExprCall);

/// Handle to a Python lambda expression node.
#[derive(Clone, Copy)]
pub(crate) struct LambdaNode<'a>(pub(in crate::hir) &'a ExprLambda);

/// Handle to a Python function definition node.
#[derive(Clone, Copy)]
pub(crate) struct FunctionDefNode<'a>(pub(in crate::hir) &'a StmtFunctionDef);

/// Handle to a Python parameter-with-default node.
#[derive(Clone, Copy)]
pub(crate) struct ParamWithDefaultNode<'a>(pub(in crate::hir) &'a ParameterWithDefault);

/// Owned handle to a Python name expression node.
#[derive(Clone)]
pub(crate) struct OwnedNameNode(pub(in crate::hir) ExprName);

/// Handle to a Python comprehension clause node.
#[derive(Clone, Copy)]
pub(crate) struct ComprehensionNode<'a>(pub(in crate::hir) &'a Comprehension);

/// Handle to a slice of Python statements.
#[derive(Clone, Copy)]
pub(crate) struct StmtSliceNode<'a>(pub(in crate::hir) &'a [Stmt]);

/// Handle to a Python pattern node.
#[derive(Clone, Copy)]
pub(crate) struct PatternNode<'a>(pub(in crate::hir) &'a Pattern);

/// Handle to a Python class pattern node.
#[derive(Clone, Copy)]
pub(crate) struct MatchClassNode<'a>(pub(in crate::hir) &'a PatternMatchClass);

/// Handle to a Python `from ... import ...` statement node.
#[derive(Clone, Copy)]
pub(crate) struct ImportFromNode<'a>(pub(in crate::hir) &'a StmtImportFrom);

/// Handle to a Python import alias node.
#[derive(Clone, Copy)]
pub(crate) struct AliasNode<'a>(pub(in crate::hir) &'a Alias);

/// Handle to a Python `assert` statement node.
#[derive(Clone, Copy)]
pub(crate) struct AssertNode<'a>(pub(in crate::hir) &'a StmtAssert);

/// Handle to a Python `try` statement node.
#[derive(Clone, Copy)]
pub(crate) struct TryNode<'a>(pub(in crate::hir) &'a StmtTry);

/// Handle to a Python `with` statement node.
#[derive(Clone, Copy)]
pub(crate) struct WithNode<'a>(pub(in crate::hir) &'a StmtWith);

/// Handle to a Python decorator node.
#[derive(Clone, Copy)]
pub(crate) struct DecoratorNode<'a>(pub(in crate::hir) &'a Decorator);

/// Handle to a Python `except` handler node.
#[derive(Clone, Copy)]
pub(crate) struct ExceptHandlerNode<'a>(pub(in crate::hir) &'a ExceptHandlerExceptHandler);

/// Handle to any Python statement node.
#[derive(Clone, Copy)]
pub(crate) struct StmtNode<'a>(pub(in crate::hir) &'a Stmt);

pub(crate) fn number_from_ast(number: &Number) -> HirNumber {
    match number {
        Number::Int(i) => HirNumber::Int {
            value: i.as_i64(),
            text: i.to_string(),
        },
        Number::Float(f) => HirNumber::Float(*f),
        Number::Complex { real, imag } => HirNumber::Complex {
            real: *real,
            imag: *imag,
        },
    }
}

macro_rules! impl_ranged {
    ($($ty:ty),* $(,)?) => {
        $(
            impl Ranged for $ty {
                fn range(&self) -> TextRange {
                    self.0.range()
                }
            }
        )*
    };
}

impl_ranged!(
    ExprNode<'_>,
    OwnedNameNode,
    NameNode<'_>,
    AttrNode<'_>,
    CallNode<'_>,
    LambdaNode<'_>,
    FunctionDefNode<'_>,
    ParamWithDefaultNode<'_>,
    ComprehensionNode<'_>,
    PatternNode<'_>,
    ImportFromNode<'_>,
    AliasNode<'_>,
    AssertNode<'_>,
    TryNode<'_>,
    WithNode<'_>,
    DecoratorNode<'_>,
    ExceptHandlerNode<'_>,
    StmtNode<'_>,
);

macro_rules! impl_inferred_type {
    ($($ty:ty),* $(,)?) => {
        $(
            impl InferredType for $ty {
                fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
                    self.0.inferred_type(model)
                }
            }
        )*
    };
}

impl_inferred_type!(
    ExprNode<'_>,
    OwnedNameNode,
    NameNode<'_>,
    AttrNode<'_>,
    CallNode<'_>,
    LambdaNode<'_>,
    FunctionDefNode<'_>,
    ParamWithDefaultNode<'_>,
    AliasNode<'_>,
    ExceptHandlerNode<'_>,
);
