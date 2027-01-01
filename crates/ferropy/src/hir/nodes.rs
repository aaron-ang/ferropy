//! Opaque HIR node handles over parsed Python syntax.
//!
//! `codegen/` operates on these handles without importing `ruff_python_ast`
//! directly.

use ruff_python_ast::{
    Alias, Arguments, AtomicNodeIndex, Comprehension, Decorator, ExceptHandler,
    ExceptHandlerExceptHandler, Expr, ExprAttribute, ExprBoolOp, ExprCall, ExprDictComp,
    ExprGenerator, ExprLambda, ExprList, ExprListComp, ExprName, ExprNamed, ExprSetComp,
    ExprStarred, ExprSubscript, ExprTuple, Keyword, Number, Parameter, ParameterWithDefault,
    Pattern, PatternMatchAs, PatternMatchClass, PatternMatchMapping, PatternMatchOr,
    PatternMatchSequence, PatternOrKeyword, Singleton, Stmt, StmtAssert, StmtAssign, StmtAugAssign,
    StmtClassDef, StmtFor, StmtFunctionDef, StmtImport, StmtImportFrom, StmtRaise, StmtTry,
    StmtWhile, StmtWith, WithItem,
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::Type;

use super::ops::{HirBoolOp, HirOperator, HirUnaryOp};
use super::span::{Offset, Span};
use crate::analysis::{Model, aliases::InferredType, flow};
use crate::{program, syntax};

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

/// Owned opaque handle to a Python name expression node (for `'static` frame storage).
#[derive(Clone)]
pub(crate) struct OwnedNameNode(pub(in crate::hir) ExprName);

/// Opaque handle to a Python comprehension clause node.
#[derive(Clone, Copy)]
pub(crate) struct ComprehensionNode<'a>(pub(in crate::hir) &'a Comprehension);

/// Opaque handle to a Python list comprehension node.
#[derive(Clone, Copy)]
pub(crate) struct ListCompNode<'a>(pub(in crate::hir) &'a ExprListComp);

/// Opaque handle to a Python set comprehension node.
#[derive(Clone, Copy)]
pub(crate) struct SetCompNode<'a>(pub(in crate::hir) &'a ExprSetComp);

/// Opaque handle to a Python dict comprehension node.
#[derive(Clone, Copy)]
pub(crate) struct DictCompNode<'a>(pub(in crate::hir) &'a ExprDictComp);

/// Opaque handle to a Python generator expression node.
#[derive(Clone, Copy)]
pub(crate) struct GeneratorNode<'a>(pub(in crate::hir) &'a ExprGenerator);

/// Opaque handle to a Python `for` statement node.
#[derive(Clone, Copy)]
pub(crate) struct ForNode<'a>(pub(in crate::hir) &'a StmtFor);

/// Opaque handle to a Python `while` statement node.
#[derive(Clone, Copy)]
pub(crate) struct WhileNode<'a>(pub(in crate::hir) &'a StmtWhile);

/// Owned expression node built from a name expression.
pub(crate) struct OwnedExprNode(Expr);

/// Opaque handle to a slice of Python statements.
#[derive(Clone, Copy)]
pub(crate) struct StmtSliceNode<'a>(pub(in crate::hir) &'a [Stmt]);

/// Owned synthetic `ExprCall` handle (e.g. zero-arg exception instantiation).
pub(crate) struct OwnedCallNode(pub(in crate::hir) ExprCall);

/// Opaque handle to a Python pattern node.
#[derive(Clone, Copy)]
pub(crate) struct PatternNode<'a>(pub(in crate::hir) &'a Pattern);

/// Opaque handle to a Python sequence pattern node.
#[derive(Clone, Copy)]
pub(crate) struct MatchSeqNode<'a>(pub(in crate::hir) &'a PatternMatchSequence);

/// Opaque handle to a Python mapping pattern node.
#[derive(Clone, Copy)]
pub(crate) struct MatchMapNode<'a>(pub(in crate::hir) &'a PatternMatchMapping);

/// Opaque handle to a Python class pattern node.
#[derive(Clone, Copy)]
pub(crate) struct MatchClassNode<'a>(pub(in crate::hir) &'a PatternMatchClass);

/// Opaque handle to a Python OR pattern node.
#[derive(Clone, Copy)]
pub(crate) struct MatchOrNode<'a>(pub(in crate::hir) &'a PatternMatchOr);

/// Singleton literal in a `match` pattern.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HirSingleton {
    None,
    True,
    False,
}

/// View of a `match` pattern without exposing `ruff_python_ast::Pattern`.
pub(crate) enum HirPattern<'a> {
    Value(ExprNode<'a>),
    Singleton(HirSingleton),
    Sequence(MatchSeqNode<'a>),
    Mapping(MatchMapNode<'a>),
    As {
        pattern: Option<PatternNode<'a>>,
        name: Option<(&'a str, Span)>,
    },
    Or(MatchOrNode<'a>),
    Class(MatchClassNode<'a>),
    Star,
}

/// Opaque handle to a Python `from ... import ...` statement node.
#[derive(Clone, Copy)]
pub(crate) struct ImportFromNode<'a>(pub(in crate::hir) &'a StmtImportFrom);

/// Opaque handle to a Python import alias node.
#[derive(Clone, Copy)]
pub(crate) struct AliasNode<'a>(pub(in crate::hir) &'a Alias);

/// Opaque handle to a Python `raise` statement node.
#[derive(Clone, Copy)]
pub(crate) struct RaiseNode<'a>(pub(in crate::hir) &'a StmtRaise);

/// Opaque handle to a Python `assert` statement node.
#[derive(Clone, Copy)]
pub(crate) struct AssertNode<'a>(pub(in crate::hir) &'a StmtAssert);

/// Opaque handle to a Python `try` statement node.
#[derive(Clone, Copy)]
pub(crate) struct TryNode<'a>(pub(in crate::hir) &'a StmtTry);

/// Opaque handle to a Python `with` statement node.
#[derive(Clone, Copy)]
pub(crate) struct WithNode<'a>(pub(in crate::hir) &'a StmtWith);

/// Opaque handle to a Python `with` item node.
#[derive(Clone, Copy)]
pub(crate) struct WithItemNode<'a>(pub(in crate::hir) &'a WithItem);

/// Opaque handle to a Python decorator node.
#[derive(Clone, Copy)]
pub(crate) struct DecoratorNode<'a>(pub(in crate::hir) &'a Decorator);

/// Opaque handle to a Python `import` statement node.
#[derive(Clone, Copy)]
pub(crate) struct ImportNode<'a>(pub(in crate::hir) &'a StmtImport);

/// Opaque handle to a Python `except` handler node.
#[derive(Clone, Copy)]
pub(crate) struct ExceptHandlerNode<'a>(pub(in crate::hir) &'a ExceptHandlerExceptHandler);

/// Opaque handle to a Python `class` definition node.
#[derive(Clone, Copy)]
pub(crate) struct ClassDefNode<'a>(pub(in crate::hir) &'a StmtClassDef);

/// Opaque handle to a Python walrus (`:=`) expression node.
#[derive(Clone, Copy)]
pub(crate) struct NamedExprNode<'a>(pub(in crate::hir) &'a ExprNamed);

/// Opaque handle to a Python boolean operation (`and`/`or`) node.
#[derive(Clone, Copy)]
pub(crate) struct BoolOpNode<'a>(pub(in crate::hir) &'a ExprBoolOp);

/// Opaque handle to a Python subscript (`x[i]`) node.
#[derive(Clone, Copy)]
pub(crate) struct SubscriptNode<'a>(pub(in crate::hir) &'a ExprSubscript);

/// Opaque handle to a Python assignment statement node.
#[derive(Clone, Copy)]
pub(crate) struct AssignNode<'a>(pub(in crate::hir) &'a StmtAssign);

/// Opaque handle to a Python augmented assignment statement node.
#[derive(Clone, Copy)]
pub(crate) struct AugAssignNode<'a>(pub(in crate::hir) &'a StmtAugAssign);

/// Opaque handle to any Python statement node.
#[derive(Clone, Copy)]
pub(crate) struct StmtNode<'a>(pub(in crate::hir) &'a Stmt);

/// Lowered Python numeric literal value.
pub(crate) enum HirNumber {
    Int { value: Option<i64>, text: String },
    Float(f64),
    Complex { real: f64, imag: f64 },
}

impl HirNumber {
    pub(crate) fn from_ast(number: &Number) -> Self {
        match number {
            Number::Int(i) => Self::Int {
                value: i.as_i64(),
                text: i.to_string(),
            },
            Number::Float(f) => Self::Float(*f),
            Number::Complex { real, imag } => Self::Complex {
                real: *real,
                imag: *imag,
            },
        }
    }
}

/// Opaque handle to an import statement (`import` or `from ... import`).
#[derive(Clone, Copy)]
pub(crate) enum ImportStmtNode<'a> {
    Import(ImportNode<'a>),
    ImportFrom(ImportFromNode<'a>),
    Other,
}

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

    pub(crate) fn is_generator(self) -> bool {
        self.0.is_generator_expr()
    }

    pub(crate) fn sequence_elts(self) -> Option<Vec<ExprNode<'a>>> {
        match self.0 {
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                Some(elts.iter().map(ExprNode).collect())
            }
            _ => None,
        }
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

    pub(crate) fn as_call(self) -> Option<CallNode<'a>> {
        match self.0 {
            Expr::Call(call) => Some(CallNode(call)),
            _ => None,
        }
    }

    pub(crate) fn string_literal(self) -> Option<&'a str> {
        match self.0 {
            Expr::StringLiteral(literal) => Some(literal.value.to_str()),
            _ => None,
        }
    }

    pub(crate) fn subscript_parts(self) -> Option<(ExprNode<'a>, ExprNode<'a>)> {
        match self.0 {
            Expr::Subscript(sub) => Some((ExprNode(&sub.value), ExprNode(&sub.slice))),
            _ => None,
        }
    }

    pub(crate) fn binop_parts(self) -> Option<(ExprNode<'a>, ExprNode<'a>)> {
        match self.0 {
            Expr::BinOp(bin) => Some((ExprNode(&bin.left), ExprNode(&bin.right))),
            _ => None,
        }
    }

    pub(crate) fn binop_with_op(self) -> Option<(ExprNode<'a>, HirOperator, ExprNode<'a>)> {
        match self.0 {
            Expr::BinOp(bin) => Some((
                ExprNode(&bin.left),
                HirOperator::from(bin.op),
                ExprNode(&bin.right),
            )),
            _ => None,
        }
    }

    pub(crate) fn as_boolop(self) -> Option<BoolOpNode<'a>> {
        match self.0 {
            Expr::BoolOp(boolop) => Some(BoolOpNode(boolop)),
            _ => None,
        }
    }

    pub(crate) fn as_unary_not(self) -> Option<ExprNode<'a>> {
        match self.0 {
            Expr::UnaryOp(unary) if HirUnaryOp::from(unary.op) == HirUnaryOp::Not => {
                Some(ExprNode(&unary.operand))
            }
            _ => None,
        }
    }

    pub(crate) fn as_await(self) -> Option<ExprNode<'a>> {
        match self.0 {
            Expr::Await(awaited) => Some(ExprNode(&awaited.value)),
            _ => None,
        }
    }

    pub(crate) fn as_subscript(self) -> Option<SubscriptNode<'a>> {
        match self.0 {
            Expr::Subscript(sub) => Some(SubscriptNode(sub)),
            _ => None,
        }
    }

    pub(crate) fn as_boolean_literal(self) -> Option<bool> {
        match self.0 {
            Expr::BooleanLiteral(lit) => Some(lit.value),
            _ => None,
        }
    }

    pub(crate) fn is_none_literal(self) -> bool {
        matches!(self.0, Expr::NoneLiteral(_))
    }

    pub(crate) fn is_number_literal(self) -> bool {
        matches!(self.0, Expr::NumberLiteral(_))
    }

    pub(crate) fn is_boolop(self) -> bool {
        self.0.is_bool_op_expr()
    }

    pub(crate) fn is_string_literal(self) -> bool {
        self.0.is_string_literal_expr()
    }

    pub(crate) fn is_constant(self) -> bool {
        syntax::constant(self.0)
    }

    pub(crate) fn is_call(self) -> bool {
        matches!(self.0, Expr::Call(_))
    }

    pub(crate) fn is_sequence_target(self) -> bool {
        matches!(self.0, Expr::Tuple(_) | Expr::List(_))
    }

    pub(crate) fn as_generator(self) -> Option<GeneratorNode<'a>> {
        match self.0 {
            Expr::Generator(generator) => Some(GeneratorNode(generator)),
            _ => None,
        }
    }

    pub(crate) fn display_elts(self) -> Option<Vec<ExprNode<'a>>> {
        match self.0 {
            Expr::Tuple(tuple) => Some(tuple.elts.iter().map(ExprNode).collect()),
            Expr::List(list) => Some(list.elts.iter().map(ExprNode).collect()),
            Expr::Set(set) => Some(set.elts.iter().map(ExprNode).collect()),
            _ => None,
        }
    }

    pub(crate) fn as_string_literal(self) -> Option<&'a str> {
        match self.0 {
            Expr::StringLiteral(literal) => Some(literal.value.to_str()),
            _ => None,
        }
    }

    pub(crate) fn is_literal(self) -> bool {
        matches!(
            self.0,
            Expr::NumberLiteral(_)
                | Expr::StringLiteral(_)
                | Expr::BytesLiteral(_)
                | Expr::BooleanLiteral(_)
                | Expr::NoneLiteral(_)
        )
    }

    pub(crate) fn tuple_elts(self) -> Option<Vec<ExprNode<'a>>> {
        match self.0 {
            Expr::Tuple(tuple) => Some(tuple.elts.iter().map(ExprNode).collect()),
            _ => None,
        }
    }

    pub(crate) fn collection_elts(self) -> Option<Vec<ExprNode<'a>>> {
        match self.0 {
            Expr::Tuple(tuple) => Some(tuple.elts.iter().map(ExprNode).collect()),
            Expr::List(list) => Some(list.elts.iter().map(ExprNode).collect()),
            Expr::Set(set) => Some(set.elts.iter().map(ExprNode).collect()),
            _ => None,
        }
    }
}

impl<'a> From<&'a Expr> for ExprNode<'a> {
    fn from(expr: &'a Expr) -> Self {
        Self(expr)
    }
}

impl<'a> From<&'a Box<Expr>> for ExprNode<'a> {
    fn from(expr: &'a Box<Expr>) -> Self {
        Self(expr)
    }
}

impl<'a> From<&'a &'a Expr> for ExprNode<'a> {
    fn from(expr: &'a &'a Expr) -> Self {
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
    pub(crate) fn from_ast(name: &'a ExprName) -> Self {
        Self(name)
    }

    pub(crate) fn as_ast(self) -> &'a ExprName {
        self.0
    }

    pub(crate) fn id(self) -> &'a str {
        self.0.id.as_str()
    }

    pub(crate) fn to_owned(self) -> OwnedNameNode {
        OwnedNameNode(self.0.clone())
    }
}

impl Ranged for OwnedNameNode {
    fn range(&self) -> TextRange {
        self.0.range()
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

    pub(crate) fn is_load(self) -> bool {
        self.0.ctx.is_load()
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

    pub(crate) fn as_ast(self) -> &'a ExprCall {
        self.0
    }

    pub(crate) fn func(self) -> ExprNode<'a> {
        ExprNode(&self.0.func)
    }

    pub(crate) fn arg_count(self) -> usize {
        self.0.arguments.len()
    }

    pub(crate) fn is_empty(self) -> bool {
        self.0.arguments.is_empty()
    }

    pub(crate) fn args_vec(self) -> Vec<ExprNode<'a>> {
        self.0.arguments.args.iter().map(ExprNode).collect()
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

    pub(crate) fn is_empty_args(self) -> bool {
        self.0.arguments.is_empty()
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
    pub(crate) fn posonly_count(self) -> usize {
        self.0
            .parameters
            .as_deref()
            .map_or(0, |parameters| parameters.posonlyargs.len())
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

    pub(crate) fn decorators(self) -> Vec<DecoratorNode<'a>> {
        self.0.decorator_list.iter().map(DecoratorNode).collect()
    }

    pub(crate) fn non_variadic_defaults(self) -> Vec<ExprNode<'a>> {
        self.0
            .parameters
            .iter_non_variadic_params()
            .filter_map(|p| p.default.as_deref().map(ExprNode))
            .collect()
    }

    pub(crate) fn name(self) -> &'a str {
        self.0.name.as_str()
    }

    pub(crate) fn name_range(self) -> Span {
        Span::from_text_range(self.0.name.range())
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

    pub(crate) fn signature_annotations(self) -> impl Iterator<Item = ExprNode<'a>> + 'a {
        let parameters = &self.0.parameters;
        [&parameters.args, &parameters.posonlyargs]
            .into_iter()
            .flatten()
            .map(|parameter| &parameter.parameter)
            .chain(parameters.vararg.as_deref())
            .chain(
                parameters
                    .kwonlyargs
                    .iter()
                    .map(|parameter| &parameter.parameter),
            )
            .chain(parameters.kwarg.as_deref())
            .filter_map(|parameter| parameter.annotation())
            .chain(self.0.returns.as_deref())
            .map(ExprNode)
    }
}

impl Ranged for FunctionDefNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl InferredType for FunctionDefNode<'_> {
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        self.0.inferred_type(model)
    }
}

impl<'a> ParameterNode<'a> {
    pub(crate) fn name(self) -> &'a str {
        self.0.name.as_str()
    }

    pub(crate) fn name_range(self) -> Span {
        Span::from_text_range(self.0.name.range())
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

impl<'a> ComprehensionNode<'a> {
    pub(crate) fn target(self) -> ExprNode<'a> {
        ExprNode(&self.0.target)
    }

    pub(crate) fn iterable(self) -> ExprNode<'a> {
        ExprNode(&self.0.iter)
    }

    pub(crate) fn is_async(self) -> bool {
        self.0.is_async
    }

    pub(crate) fn ifs(self) -> impl Iterator<Item = ExprNode<'a>> + 'a {
        self.0.ifs.iter().map(ExprNode)
    }
}

impl Ranged for ComprehensionNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> ListCompNode<'a> {
    pub(crate) fn from_ast(comp: &'a ExprListComp) -> Self {
        Self(comp)
    }

    pub(crate) fn elt(self) -> ExprNode<'a> {
        ExprNode(&self.0.elt)
    }

    pub(crate) fn generators(self) -> Vec<ComprehensionNode<'a>> {
        self.0.generators.iter().map(ComprehensionNode).collect()
    }
}

impl Ranged for ListCompNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> SetCompNode<'a> {
    pub(crate) fn from_ast(comp: &'a ExprSetComp) -> Self {
        Self(comp)
    }

    pub(crate) fn elt(self) -> ExprNode<'a> {
        ExprNode(&self.0.elt)
    }

    pub(crate) fn generators(self) -> Vec<ComprehensionNode<'a>> {
        self.0.generators.iter().map(ComprehensionNode).collect()
    }
}

impl Ranged for SetCompNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> DictCompNode<'a> {
    pub(crate) fn from_ast(comp: &'a ExprDictComp) -> Self {
        Self(comp)
    }

    pub(crate) fn key(self) -> Option<ExprNode<'a>> {
        self.0.key.as_deref().map(ExprNode)
    }

    pub(crate) fn value(self) -> ExprNode<'a> {
        ExprNode(&self.0.value)
    }

    pub(crate) fn generators(self) -> Vec<ComprehensionNode<'a>> {
        self.0.generators.iter().map(ComprehensionNode).collect()
    }
}

impl Ranged for DictCompNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> GeneratorNode<'a> {
    pub(crate) fn from_ast(generator: &'a ExprGenerator) -> Self {
        Self(generator)
    }

    pub(crate) fn elt(self) -> ExprNode<'a> {
        ExprNode(&self.0.elt)
    }

    pub(crate) fn generators(self) -> Vec<ComprehensionNode<'a>> {
        self.0.generators.iter().map(ComprehensionNode).collect()
    }
}

impl Ranged for GeneratorNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> ForNode<'a> {
    pub(crate) fn from_ast(stmt: &'a StmtFor) -> Self {
        Self(stmt)
    }

    pub(crate) fn start(self) -> Offset {
        Offset::from_text_size(self.0.start())
    }
}

impl<'a> StmtSliceNode<'a> {
    pub(crate) fn as_ast(self) -> &'a [Stmt] {
        self.0
    }
}

impl OwnedCallNode {
    pub(crate) fn empty(func: ExprNode<'_>) -> Self {
        Self(ExprCall {
            node_index: AtomicNodeIndex::NONE,
            range_start: func.start(),
            func: Box::new(func.0.clone()),
            arguments: Arguments {
                node_index: AtomicNodeIndex::NONE,
                range: func.range(),
                args: [].into(),
                keywords: [].into(),
            },
        })
    }

    pub(crate) fn as_node(&self) -> CallNode<'_> {
        CallNode(&self.0)
    }
}

impl<'a> PatternNode<'a> {
    pub(crate) fn from_ast(pattern: &'a Pattern) -> Self {
        Self(pattern)
    }

    pub(crate) fn is_ignored_wildcard(self) -> bool {
        self.0.is_wildcard() && self.0.capture_name().is_none()
    }

    pub(crate) fn is_match_star(self) -> bool {
        self.0.is_match_star()
    }

    pub(crate) fn capture_name(self) -> Option<(&'a str, Span)> {
        self.0
            .capture_name()
            .map(|name| (name.id.as_str(), Span::from_text_range(name.range())))
    }

    pub(crate) fn kind(self) -> HirPattern<'a> {
        match self.0 {
            Pattern::MatchValue(pattern) => HirPattern::Value(ExprNode(&pattern.value)),
            Pattern::MatchSingleton(pattern) => HirPattern::Singleton(match pattern.value {
                Singleton::None => HirSingleton::None,
                Singleton::True => HirSingleton::True,
                Singleton::False => HirSingleton::False,
            }),
            Pattern::MatchSequence(pattern) => HirPattern::Sequence(MatchSeqNode(pattern)),
            Pattern::MatchMapping(pattern) => HirPattern::Mapping(MatchMapNode(pattern)),
            Pattern::MatchAs(PatternMatchAs { pattern, name, .. }) => HirPattern::As {
                pattern: pattern.as_deref().map(PatternNode),
                name: name
                    .as_ref()
                    .map(|id| (id.id.as_str(), Span::from_text_range(id.range()))),
            },
            Pattern::MatchOr(pattern) => HirPattern::Or(MatchOrNode(pattern)),
            Pattern::MatchClass(pattern) => HirPattern::Class(MatchClassNode(pattern)),
            Pattern::MatchStar(_) => HirPattern::Star,
        }
    }
}

impl Ranged for PatternNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> MatchSeqNode<'a> {
    pub(crate) fn patterns(self) -> Vec<PatternNode<'a>> {
        self.0.patterns.iter().map(PatternNode).collect()
    }
}

impl<'a> MatchMapNode<'a> {
    pub(crate) fn key_pattern_pairs(
        self,
    ) -> impl Iterator<Item = (ExprNode<'a>, PatternNode<'a>)> + 'a {
        self.0
            .key_pattern_pairs()
            .map(|(key, pattern)| (ExprNode(key), PatternNode(pattern)))
    }

    pub(crate) fn rest(self) -> Option<(&'a str, Span)> {
        self.0
            .rest()
            .map(|name| (name.id.as_str(), Span::from_text_range(name.range())))
    }
}

impl<'a> MatchClassNode<'a> {
    pub(crate) fn cls(self) -> ExprNode<'a> {
        ExprNode(&self.0.cls)
    }

    pub(crate) fn positionals(self) -> impl Iterator<Item = PatternNode<'a>> + 'a {
        self.0.arguments.iter_positionals().map(PatternNode)
    }

    pub(crate) fn all_argument_patterns(self) -> impl Iterator<Item = PatternNode<'a>> + 'a {
        self.0
            .arguments
            .items
            .iter()
            .map(PatternOrKeyword::pattern)
            .map(PatternNode)
    }
}

impl<'a> MatchOrNode<'a> {
    pub(crate) fn patterns(self) -> impl Iterator<Item = PatternNode<'a>> + 'a {
        self.0.patterns.iter().map(PatternNode)
    }
}

impl<'a> ImportFromNode<'a> {
    pub(crate) fn as_ast(self) -> &'a StmtImportFrom {
        self.0
    }

    pub(crate) fn module(self) -> Option<&'a str> {
        self.0.module.as_deref()
    }

    pub(crate) fn level(self) -> u32 {
        self.0.level
    }

    pub(crate) fn is_lazy(self) -> bool {
        self.0.is_lazy
    }

    pub(crate) fn names(self) -> impl Iterator<Item = AliasNode<'a>> + 'a {
        self.0.names.iter().map(AliasNode)
    }
}

impl Ranged for ImportFromNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> AliasNode<'a> {
    pub(crate) fn as_ast(self) -> &'a Alias {
        self.0
    }

    pub(crate) fn name(self) -> &'a str {
        self.0.name.as_str()
    }

    pub(crate) fn asname(self) -> Option<&'a str> {
        self.0.asname.as_deref()
    }

    pub(crate) fn bound_ident(self) -> (&'a str, Span) {
        let ident = self.0.asname.as_ref().unwrap_or(&self.0.name);
        (ident.as_str(), Span::from_text_range(ident.range()))
    }

    pub(crate) fn bound_name(self, from: bool) -> &'a str {
        program::bound_name(self.0, from)
    }
}

impl InferredType for AliasNode<'_> {
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        self.0.inferred_type(model)
    }
}

impl Ranged for AliasNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> RaiseNode<'a> {
    pub(crate) fn from_ast(raise: &'a StmtRaise) -> Self {
        Self(raise)
    }

    pub(crate) fn exc(self) -> Option<ExprNode<'a>> {
        self.0.exc.as_deref().map(ExprNode)
    }

    pub(crate) fn cause(self) -> Option<ExprNode<'a>> {
        self.0.cause.as_deref().map(ExprNode)
    }
}

impl Ranged for RaiseNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> AssertNode<'a> {
    pub(crate) fn from_ast(assert: &'a StmtAssert) -> Self {
        Self(assert)
    }

    pub(crate) fn test(self) -> ExprNode<'a> {
        ExprNode(&self.0.test)
    }

    pub(crate) fn msg(self) -> Option<ExprNode<'a>> {
        self.0.msg.as_deref().map(ExprNode)
    }
}

impl Ranged for AssertNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> TryNode<'a> {
    pub(crate) fn from_ast(try_stmt: &'a StmtTry) -> Self {
        Self(try_stmt)
    }

    pub(crate) fn is_star(self) -> bool {
        self.0.is_star
    }

    pub(crate) fn body(self) -> StmtSliceNode<'a> {
        StmtSliceNode(&self.0.body)
    }

    pub(crate) fn has_handlers(self) -> bool {
        !self.0.handlers.is_empty()
    }

    pub(crate) fn has_finalbody(self) -> bool {
        !self.0.finalbody.is_empty()
    }

    pub(crate) fn handler_names(self) -> impl Iterator<Item = &'a str> + 'a {
        self.0.handlers.iter().filter_map(|handler| match handler {
            ExceptHandler::ExceptHandler(handler) => handler.name.as_deref(),
        })
    }
}

impl Ranged for TryNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> WithNode<'a> {
    pub(crate) fn from_ast(with_stmt: &'a StmtWith) -> Self {
        Self(with_stmt)
    }

    pub(crate) fn is_async(self) -> bool {
        self.0.is_async
    }

    pub(crate) fn body(self) -> StmtSliceNode<'a> {
        StmtSliceNode(&self.0.body)
    }

    pub(crate) fn items(self) -> Vec<WithItemNode<'a>> {
        self.0.items.iter().map(WithItemNode).collect()
    }
}

impl Ranged for WithNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> WithItemNode<'a> {
    pub(crate) fn context_expr(self) -> ExprNode<'a> {
        ExprNode(&self.0.context_expr)
    }

    pub(crate) fn optional_vars(self) -> Option<ExprNode<'a>> {
        self.0.optional_vars.as_deref().map(ExprNode)
    }
}

impl<'a> DecoratorNode<'a> {
    pub(crate) fn expression(self) -> ExprNode<'a> {
        ExprNode(&self.0.expression)
    }
}

impl Ranged for DecoratorNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> ImportNode<'a> {
    pub(crate) fn is_lazy(self) -> bool {
        self.0.is_lazy
    }

    pub(crate) fn names(self) -> impl Iterator<Item = AliasNode<'a>> + 'a {
        self.0.names.iter().map(AliasNode)
    }
}

impl<'a> ImportStmtNode<'a> {
    pub(crate) fn from_ast(stmt: &'a Stmt) -> Self {
        match stmt {
            Stmt::Import(import) => Self::Import(ImportNode(import)),
            Stmt::ImportFrom(import) => Self::ImportFrom(ImportFromNode(import)),
            _ => Self::Other,
        }
    }
}

impl<'a> ExceptHandlerNode<'a> {
    pub(crate) fn from_ast(handler: &'a ExceptHandlerExceptHandler) -> Self {
        Self(handler)
    }

    pub(crate) fn type_(self) -> Option<ExprNode<'a>> {
        self.0.type_.as_deref().map(ExprNode)
    }

    pub(crate) fn name(self) -> Option<&'a str> {
        self.0.name.as_deref()
    }

    pub(crate) fn name_ident(self) -> Option<(&'a str, Span)> {
        self.0
            .name
            .as_ref()
            .map(|ident| (ident.as_str(), Span::from_text_range(ident.range())))
    }

    pub(crate) fn body(self) -> StmtSliceNode<'a> {
        StmtSliceNode(&self.0.body)
    }
}

impl Ranged for ExceptHandlerNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl InferredType for ExceptHandlerNode<'_> {
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        self.0.inferred_type(model)
    }
}

impl OwnedNameNode {
    pub(crate) fn id(&self) -> &str {
        self.0.id.as_str()
    }
}

impl InferredType for OwnedNameNode {
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        self.0.inferred_type(model)
    }
}

impl<'a> ClassDefNode<'a> {
    pub(crate) fn from_ast(class: &'a StmtClassDef) -> Self {
        Self(class)
    }

    pub(crate) fn as_ast(self) -> &'a StmtClassDef {
        self.0
    }

    pub(crate) fn name(self) -> &'a str {
        self.0.name.as_str()
    }

    pub(crate) fn name_range(self) -> Span {
        Span::from_text_range(self.0.name.range())
    }

    pub(crate) fn bases(self) -> Vec<ExprNode<'a>> {
        self.0.bases().iter().map(ExprNode).collect()
    }

    pub(crate) fn decorators(self) -> Vec<DecoratorNode<'a>> {
        self.0.decorator_list.iter().map(DecoratorNode).collect()
    }

    pub(crate) fn body(self) -> Vec<StmtNode<'a>> {
        self.0.body.iter().map(StmtNode).collect()
    }

    pub(crate) fn keywords(self) -> impl Iterator<Item = KeywordNode<'a>> + 'a {
        self.0
            .arguments
            .as_deref()
            .into_iter()
            .flat_map(|arguments| arguments.keywords.iter().map(KeywordNode))
    }

    pub(crate) fn init_subclass_call(self) -> OwnedCallNode {
        let (parent, arguments) = self
            .0
            .bases()
            .first()
            .zip(self.0.arguments.as_deref())
            .expect("the class has a parent");
        let keywords: Vec<_> = arguments
            .keywords
            .iter()
            .filter(|kw| kw.arg.as_deref() != Some("metaclass"))
            .cloned()
            .collect();
        OwnedCallNode(ExprCall {
            node_index: AtomicNodeIndex::NONE,
            range_start: self.0.name.start(),
            func: Box::new(parent.clone()),
            arguments: Arguments {
                args: [].into(),
                keywords: keywords.into(),
                ..arguments.clone()
            },
        })
    }
}

impl Ranged for ClassDefNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> NamedExprNode<'a> {
    pub(crate) fn from_ast(named: &'a ExprNamed) -> Self {
        Self(named)
    }

    pub(crate) fn target(self) -> ExprNode<'a> {
        ExprNode(&self.0.target)
    }

    pub(crate) fn value(self) -> ExprNode<'a> {
        ExprNode(&self.0.value)
    }
}

impl Ranged for NamedExprNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> BoolOpNode<'a> {
    pub(crate) fn from_ast(boolop: &'a ExprBoolOp) -> Self {
        Self(boolop)
    }

    pub(crate) fn op(self) -> HirBoolOp {
        HirBoolOp::from(self.0.op)
    }

    pub(crate) fn values(self) -> Vec<ExprNode<'a>> {
        self.0.values.iter().map(ExprNode).collect()
    }
}

impl Ranged for BoolOpNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> SubscriptNode<'a> {
    pub(crate) fn from_ast(sub: &'a ExprSubscript) -> Self {
        Self(sub)
    }

    pub(crate) fn as_ast(self) -> &'a ExprSubscript {
        self.0
    }

    pub(crate) fn value(self) -> ExprNode<'a> {
        ExprNode(&self.0.value)
    }

    pub(crate) fn slice(self) -> ExprNode<'a> {
        ExprNode(&self.0.slice)
    }

    pub(crate) fn slice_bounds(self) -> Option<[Option<ExprNode<'a>>; 3]> {
        let slice = self.0.slice.as_slice_expr()?;
        Some([&slice.lower, &slice.upper, &slice.step].map(|bound| bound.as_deref().map(ExprNode)))
    }
}

impl Ranged for SubscriptNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> AssignNode<'a> {
    pub(crate) fn from_ast(assign: &'a StmtAssign) -> Self {
        Self(assign)
    }

    pub(crate) fn targets(self) -> Vec<ExprNode<'a>> {
        self.0.targets.iter().map(ExprNode).collect()
    }

    pub(crate) fn value(self) -> ExprNode<'a> {
        ExprNode(&self.0.value)
    }
}

impl Ranged for AssignNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> AugAssignNode<'a> {
    pub(crate) fn from_ast(assign: &'a StmtAugAssign) -> Self {
        Self(assign)
    }

    pub(crate) fn target(self) -> ExprNode<'a> {
        ExprNode(&self.0.target)
    }

    pub(crate) fn value(self) -> ExprNode<'a> {
        ExprNode(&self.0.value)
    }

    pub(crate) fn op(self) -> HirOperator {
        self.0.op.into()
    }
}

impl Ranged for AugAssignNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl<'a> StmtNode<'a> {
    pub(crate) fn from_ast(stmt: &'a Stmt) -> Self {
        Self(stmt)
    }

    pub(crate) fn as_ast(self) -> &'a Stmt {
        self.0
    }

    pub(crate) fn assign_call_args(self) -> Option<(ExprNode<'a>, Vec<ExprNode<'a>>)> {
        let Stmt::Assign(assign) = self.0 else {
            return None;
        };
        let Expr::Call(call) = assign.value.as_ref() else {
            return None;
        };
        let args = call
            .arguments
            .iter_source_order()
            .map(|arg| ExprNode(arg.value()))
            .collect();
        Some((ExprNode(&call.func), args))
    }

    pub(crate) fn as_ann_assign(
        self,
    ) -> Option<(ExprNode<'a>, ExprNode<'a>, Option<ExprNode<'a>>)> {
        let Stmt::AnnAssign(assign) = self.0 else {
            return None;
        };
        Some((
            ExprNode(&assign.target),
            ExprNode(&assign.annotation),
            assign.value.as_deref().map(ExprNode),
        ))
    }

    pub(crate) fn as_assign(self) -> Option<AssignNode<'a>> {
        match self.0 {
            Stmt::Assign(assign) => Some(AssignNode(assign)),
            _ => None,
        }
    }

    pub(crate) fn as_function_def(self) -> Option<FunctionDefNode<'a>> {
        match self.0 {
            Stmt::FunctionDef(def) => Some(FunctionDefNode(def)),
            _ => None,
        }
    }

    pub(crate) fn is_pass(self) -> bool {
        matches!(self.0, Stmt::Pass(_))
    }

    pub(crate) fn is_string_expr(self) -> bool {
        matches!(self.0, Stmt::Expr(expr) if expr.value.is_string_literal_expr())
    }
}

impl<'a> ForNode<'a> {
    pub(crate) fn is_async(self) -> bool {
        self.0.is_async
    }

    pub(crate) fn is_generator_iter(self) -> bool {
        self.0.iter.is_generator_expr()
    }

    pub(crate) fn iterable(self) -> ExprNode<'a> {
        ExprNode(&self.0.iter)
    }

    pub(crate) fn target(self) -> ExprNode<'a> {
        ExprNode(&self.0.target)
    }

    pub(crate) fn body(self) -> StmtSliceNode<'a> {
        StmtSliceNode(&self.0.body)
    }

    pub(crate) fn has_orelse(self) -> bool {
        !self.0.orelse.is_empty()
    }
}

impl<'a> WhileNode<'a> {
    pub(crate) fn from_ast(stmt: &'a StmtWhile) -> Self {
        Self(stmt)
    }

    pub(crate) fn is_endless(self) -> bool {
        flow::is_true(&self.0.test)
    }

    pub(crate) fn test(self) -> ExprNode<'a> {
        ExprNode(&self.0.test)
    }

    pub(crate) fn body(self) -> StmtSliceNode<'a> {
        StmtSliceNode(&self.0.body)
    }

    pub(crate) fn has_orelse(self) -> bool {
        !self.0.orelse.is_empty()
    }
}

impl Ranged for WhileNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

impl OwnedExprNode {
    pub(crate) fn from_name(name: NameNode<'_>) -> Self {
        Self(Expr::Name(name.0.clone()))
    }

    pub(crate) fn as_node(&self) -> ExprNode<'_> {
        ExprNode(&self.0)
    }
}

impl<'a> FunctionDefNode<'a> {
    pub(crate) fn setter_annotation(self) -> Option<ExprNode<'a>> {
        self.0
            .parameters
            .iter_non_variadic_params()
            .nth(1)?
            .annotation()
            .map(ExprNode)
    }
}

impl Ranged for StmtNode<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}
