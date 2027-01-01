//! Opaque HIR node handles over parsed Python syntax.
//!
//! `codegen/` operates on these handles without importing `ruff_python_ast`
//! directly.

use ruff_python_ast::{
    Expr, ExprAttribute, ExprCall, ExprLambda, ExprName, ExprStarred, Keyword, Parameter,
    ParameterWithDefault, StmtFunctionDef,
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::Type;

use crate::analysis::{Model, aliases::InferredType};

/// Opaque handle to a Python expression node.
#[derive(Clone, Copy)]
pub(crate) struct ExprNode<'a>(pub(in crate::hir) &'a Expr);

/// Opaque handle to a Python name expression node.
#[derive(Clone, Copy)]
pub(crate) struct NameNode<'a>(pub(in crate::hir) &'a ExprName);

/// Opaque handle to a Python attribute expression node.
#[derive(Clone, Copy)]
pub(crate) struct AttrNode<'a>(pub(in crate::hir) &'a ExprAttribute);

/// Opaque handle to a Python call expression node.
#[derive(Clone, Copy)]
pub(crate) struct CallNode<'a>(pub(in crate::hir) &'a ExprCall);

/// Opaque handle to a Python starred expression node.
#[derive(Clone, Copy)]
pub(crate) struct StarredNode<'a>(pub(in crate::hir) &'a ExprStarred);

/// Opaque handle to a Python lambda expression node.
#[derive(Clone, Copy)]
pub(crate) struct LambdaNode<'a>(pub(in crate::hir) &'a ExprLambda);

/// Opaque handle to a Python function definition node.
#[derive(Clone, Copy)]
pub(crate) struct FunctionDefNode<'a>(pub(in crate::hir) &'a StmtFunctionDef);

/// Opaque handle to a Python function parameter node.
#[derive(Clone, Copy)]
pub(crate) struct ParameterNode<'a>(pub(in crate::hir) &'a Parameter);

/// Opaque handle to a Python parameter-with-default node.
#[derive(Clone, Copy)]
pub(crate) struct ParamWithDefaultNode<'a>(pub(in crate::hir) &'a ParameterWithDefault);

/// Opaque handle to a Python keyword argument node.
#[derive(Clone, Copy)]
pub(crate) struct KeywordNode<'a>(pub(in crate::hir) &'a Keyword);

impl<'a> ExprNode<'a> {
    pub(crate) fn from_ast(expr: &'a Expr) -> Self {
        Self(expr)
    }

    pub(crate) fn as_ast(self) -> &'a Expr {
        self.0
    }

    pub(crate) fn is_name(self) -> bool {
        self.0.is_name_expr()
    }

    pub(crate) fn is_starred(self) -> bool {
        self.0.is_starred_expr()
    }

    pub(crate) fn as_name(self) -> Option<NameNode<'a>> {
        match self.0 {
            Expr::Name(name) => Some(NameNode(name)),
            _ => None,
        }
    }

    pub(crate) fn as_attr(self) -> Option<AttrNode<'a>> {
        match self.0 {
            Expr::Attribute(attr) => Some(AttrNode(attr)),
            _ => None,
        }
    }

    pub(crate) fn as_starred(self) -> Option<StarredNode<'a>> {
        match self.0 {
            Expr::Starred(starred) => Some(StarredNode(starred)),
            _ => None,
        }
    }

    pub(crate) fn as_lambda(self) -> Option<LambdaNode<'a>> {
        match self.0 {
            Expr::Lambda(lambda) => Some(LambdaNode(lambda)),
            _ => None,
        }
    }
}

impl<'a> From<&'a Expr> for ExprNode<'a> {
    fn from(expr: &'a Expr) -> Self {
        Self(expr)
    }
}

impl Ranged for ExprNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl InferredType for ExprNode<'_> {
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        self.0.inferred_type(model)
    }
}

impl<'a> NameNode<'a> {
    pub(crate) fn as_ast(self) -> &'a ExprName {
        self.0
    }

    pub(crate) fn id(self) -> &'a str {
        self.0.id.as_str()
    }
}

impl Ranged for NameNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl InferredType for NameNode<'_> {
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        self.0.inferred_type(model)
    }
}

impl<'a> AttrNode<'a> {
    pub(crate) fn from_ast(attr: &'a ExprAttribute) -> Self {
        Self(attr)
    }

    pub(crate) fn as_ast(self) -> &'a ExprAttribute {
        self.0
    }

    pub(crate) fn value(self) -> ExprNode<'a> {
        ExprNode(&self.0.value)
    }

    pub(crate) fn attr(self) -> &'a str {
        self.0.attr.as_str()
    }
}

impl Ranged for AttrNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl InferredType for AttrNode<'_> {
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        self.0.inferred_type(model)
    }
}

impl<'a> CallNode<'a> {
    pub(crate) fn from_ast(call: &'a ExprCall) -> Self {
        Self(call)
    }

    pub(crate) fn func(self) -> ExprNode<'a> {
        ExprNode(&self.0.func)
    }

    pub(crate) fn arg_count(self) -> usize {
        self.0.arguments.len()
    }

    pub(crate) fn args(self) -> impl Iterator<Item = ExprNode<'a>> + 'a {
        self.0.arguments.args.iter().map(ExprNode)
    }

    pub(crate) fn args_from(self, start: usize) -> impl Iterator<Item = ExprNode<'a>> + 'a {
        self.0.arguments.args[start..].iter().map(ExprNode)
    }

    pub(crate) fn single_starred_arg(self) -> Option<StarredNode<'a>> {
        match &*self.0.arguments.args {
            [Expr::Starred(starred)] => Some(StarredNode(starred)),
            _ => None,
        }
    }

    pub(crate) fn has_keywords(self) -> bool {
        !self.0.arguments.keywords.is_empty()
    }

    pub(crate) fn keywords(self) -> impl Iterator<Item = KeywordNode<'a>> + 'a {
        self.0.arguments.keywords.iter().map(KeywordNode)
    }
}

impl Ranged for CallNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl InferredType for CallNode<'_> {
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        self.0.inferred_type(model)
    }
}

impl<'a> StarredNode<'a> {
    pub(crate) fn value(self) -> ExprNode<'a> {
        ExprNode(&self.0.value)
    }
}

impl Ranged for StarredNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> LambdaNode<'a> {
    pub(crate) fn as_ast(self) -> &'a ExprLambda {
        self.0
    }

    pub(crate) fn non_variadic_params(self) -> Vec<ParamWithDefaultNode<'a>> {
        self.0
            .parameters
            .as_deref()
            .map_or_else(Vec::new, |parameters| {
                parameters
                    .iter_non_variadic_params()
                    .map(ParamWithDefaultNode)
                    .collect()
            })
    }

    pub(crate) fn body(self) -> ExprNode<'a> {
        ExprNode(&self.0.body)
    }
}

impl Ranged for LambdaNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl InferredType for LambdaNode<'_> {
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        self.0.inferred_type(model)
    }
}

impl<'a> FunctionDefNode<'a> {
    pub(crate) fn from_ast(def: &'a StmtFunctionDef) -> Self {
        Self(def)
    }

    pub(crate) fn as_ast(self) -> &'a StmtFunctionDef {
        self.0
    }

    pub(crate) fn name(self) -> &'a str {
        self.0.name.as_str()
    }

    pub(crate) fn is_async(self) -> bool {
        self.0.is_async
    }

    pub(crate) fn returns(self) -> Option<ExprNode<'a>> {
        self.0.returns.as_deref().map(ExprNode)
    }

    pub(crate) fn parameters(self) -> impl Iterator<Item = ParameterNode<'a>> + 'a {
        self.0
            .parameters
            .iter_non_variadic_params()
            .map(|param| ParameterNode(&param.parameter))
            .chain(self.0.parameters.vararg.as_deref().map(ParameterNode))
            .chain(self.0.parameters.kwarg.as_deref().map(ParameterNode))
    }

    pub(crate) fn all_params_with_variadic_flag(
        self,
    ) -> impl Iterator<Item = (ParameterNode<'a>, bool)> + 'a {
        self.0
            .parameters
            .iter()
            .map(|param| (ParameterNode(param.as_parameter()), param.is_variadic()))
    }
}

impl Ranged for FunctionDefNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> ParameterNode<'a> {
    pub(crate) fn name(self) -> &'a str {
        self.0.name.as_str()
    }

    pub(crate) fn name_range(self) -> TextRange {
        self.0.name.range()
    }

    pub(crate) fn annotation(self) -> Option<ExprNode<'a>> {
        self.0.annotation.as_deref().map(ExprNode)
    }
}

impl Ranged for ParameterNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> ParamWithDefaultNode<'a> {
    pub(crate) fn name(self) -> &'a str {
        self.0.name().as_str()
    }

    pub(crate) fn default(self) -> Option<ExprNode<'a>> {
        self.0.default.as_deref().map(ExprNode)
    }
}

impl Ranged for ParamWithDefaultNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl InferredType for ParamWithDefaultNode<'_> {
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        self.0.inferred_type(model)
    }
}

impl<'a> KeywordNode<'a> {
    pub(crate) fn arg(self) -> Option<&'a str> {
        self.0.arg.as_deref()
    }

    pub(crate) fn value(self) -> ExprNode<'a> {
        ExprNode(&self.0.value)
    }
}

impl Ranged for KeywordNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}
