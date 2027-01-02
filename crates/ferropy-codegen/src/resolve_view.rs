//! Ergonomic query view over [`ferropy_hir::frontend::Frontend`] and
//! [`ferropy_hir::syntax::SyntaxArena`] used inside `codegen/`.

use std::collections::HashSet;

use anyhow::Result;
use ferropy_hir::builtins::Builtin;
use ferropy_hir::frontend::Frontend;
use ferropy_hir::handles::NameHandle;
use ferropy_hir::library::Function;
use ferropy_hir::ops::HirPythonVersion;
use ferropy_hir::query::{AsyncKind, BuiltinClass, FunctionRead, QueryContext, Role, TypedNode};
use ferropy_hir::rust_type::RustType;
use ferropy_hir::span::{Offset, Span};
use ferropy_hir::syntax::{
    AliasNode, AssertNode, CallNode, ComprehensionNode, DecoratorNode, ExprNode, FunctionDefNode,
    GeneratorNode, ImportFromNode, LambdaNode, MatchClassNode, NameNode, PatternNode, StmtNode,
    StmtSliceNode, SyntaxArena, TryNode, WithItemNode, WithNode,
};

/// Lightweight, `'db`-free query handle passed through code generation.
#[derive(Clone, Copy)]
pub(super) struct ResolveView<'a> {
    pub(super) frontend: &'a dyn Frontend,
    pub(super) ctx: QueryContext,
    pub(super) syntax: &'a SyntaxArena,
}

impl<'a> ResolveView<'a> {
    pub(super) fn location(self, offset: Offset) -> String {
        self.frontend.location(self.ctx, offset)
    }

    pub(super) fn ty(self, node: impl Into<TypedNode>) -> Result<RustType> {
        self.frontend.ty(self.ctx, node.into())
    }

    pub(super) fn python_type(self, node: impl Into<TypedNode>) -> String {
        self.frontend.python_type(self.ctx, node.into())
    }

    pub(super) fn python_type_node(self, expr: ExprNode<'_>) -> String {
        self.python_type(expr)
    }

    pub(super) fn is_never(self, expr: ExprNode<'_>) -> bool {
        self.frontend.is_never(self.ctx, expr.handle())
    }

    pub(super) fn is_valued_type(self, name: &str) -> bool {
        self.frontend.is_valued_type(name)
    }

    pub(super) fn holds_only_objects(self, expr: ExprNode<'_>) -> bool {
        self.frontend.holds_only_objects(self.ctx, expr.handle())
    }

    pub(super) fn specializes(self, expr: ExprNode<'_>) -> bool {
        self.frontend.specializes(self.ctx, expr.handle())
    }

    pub(super) fn named_builtin(self, expr: ExprNode<'_>) -> Option<Builtin> {
        self.frontend.named_builtin(self.ctx, expr.handle())
    }

    pub(super) fn is_builtin(self, expr: ExprNode<'_>, name: &str) -> bool {
        self.frontend.is_builtin(self.ctx, expr.handle(), name)
    }

    pub(super) fn builtin_class(self, expr: ExprNode<'_>) -> Option<&'static str> {
        self.frontend.builtin_class(self.ctx, expr.handle())
    }

    pub(super) fn builtin_class_info(
        self,
        expr: ExprNode<'_>,
    ) -> Option<(BuiltinClass, bool, bool)> {
        self.frontend.builtin_class_info(self.ctx, expr.handle())
    }

    pub(super) fn aliased_builtin_class_info(
        self,
        expr: ExprNode<'_>,
    ) -> Option<(BuiltinClass, bool, bool)> {
        self.frontend
            .aliased_builtin_class_info(self.ctx, expr.handle())
    }

    pub(super) fn is_aliased_builtin(self, expr: ExprNode<'_>) -> bool {
        self.frontend.is_aliased_builtin(self.ctx, expr.handle())
    }

    pub(super) fn is_super(self, expr: ExprNode<'_>) -> bool {
        self.frontend.is_super(self.ctx, expr.handle())
    }

    pub(super) fn is_str_class_method(self, expr: ExprNode<'_>) -> bool {
        self.frontend.is_str_class_method(self.ctx, expr.handle())
    }

    pub(super) fn is_param_spec_attribute(self, expr: ExprNode<'_>) -> bool {
        self.frontend
            .is_param_spec_attribute(self.ctx, expr.handle())
    }

    pub(super) fn is_object_setattr(self, func: ExprNode<'_>) -> bool {
        self.frontend.is_object_setattr(self.ctx, func.handle())
    }

    pub(super) fn binding_callable_name(
        self,
        module: usize,
        name: &str,
    ) -> Option<(usize, String)> {
        self.frontend.binding_callable_name(module, name)
    }

    pub(super) fn library_function(self, func: ExprNode<'_>) -> Option<&'static Function> {
        self.frontend.library_function(self.ctx, func.handle())
    }

    pub(super) fn async_operation(
        self,
        call: CallNode<'_>,
    ) -> Option<(AsyncKind, ExprNode<'a>, Vec<ExprNode<'a>>)> {
        let (kind, target, args) = self.frontend.async_operation(self.ctx, call.handle())?;
        Some((
            kind,
            self.syntax.expr(target),
            args.into_iter().map(|h| self.syntax.expr(h)).collect(),
        ))
    }

    pub(super) fn names_function(self, name: NameNode<'_>) -> bool {
        self.frontend.names_function(self.ctx, name.handle())
    }

    pub(super) fn function_read(self, expr: ExprNode<'_>) -> FunctionRead {
        self.frontend.function_read(self.ctx, expr.handle())
    }

    pub(super) fn reads_overload(self, name: NameNode<'_>) -> bool {
        self.frontend.reads_overload(self.ctx, name.handle())
    }

    pub(super) fn is_overload_def(self, def: FunctionDefNode<'_>) -> bool {
        self.frontend.is_overload_def(self.ctx, def.handle())
    }

    pub(super) fn is_decorated_def(self, def: FunctionDefNode<'_>) -> bool {
        self.frontend.is_decorated_def(self.ctx, def.handle())
    }

    pub(super) fn running_decorators(self, def: FunctionDefNode<'_>) -> Vec<DecoratorNode<'a>> {
        self.frontend
            .running_decorators(self.ctx, def.handle())
            .into_iter()
            .map(|h| DecoratorNode::new(self.syntax, h))
            .collect()
    }

    pub(super) fn is_marker_decorator(self, decorator: DecoratorNode<'_>) -> bool {
        self.frontend
            .is_marker_decorator(self.ctx, decorator.handle())
    }

    pub(super) fn reads_alias_name(self, name: NameNode<'_>) -> bool {
        self.frontend.reads_alias_name(self.ctx, name.handle())
    }

    pub(super) fn is_implicit(self, name: NameNode<'_>) -> bool {
        self.frontend.is_implicit(self.ctx, name.handle())
    }

    pub(super) fn is_implicit_name(self, name: NameNode<'_>) -> bool {
        self.frontend.is_implicit_name(self.ctx, name.handle())
    }

    pub(super) fn is_final(self, name: NameNode<'_>) -> bool {
        self.frontend.is_final(self.ctx, name.handle())
    }

    pub(super) fn is_overloaded(self, module: usize, name: &str) -> bool {
        self.frontend.is_overloaded(module, name)
    }

    pub(super) fn is_overloaded_method(self, module: usize, owner: usize, name: &str) -> bool {
        self.frontend.is_overloaded_method(module, owner, name)
    }

    pub(super) fn is_descriptor_def(self, def: FunctionDefNode<'_>) -> bool {
        self.frontend.is_descriptor_def(self.ctx, def.handle())
    }

    pub(super) fn module_of(self, expr: ExprNode<'_>) -> Option<usize> {
        self.frontend.module_of(self.ctx, expr.handle())
    }

    pub(super) fn package_binds_name(self, package: usize, name: &str) -> bool {
        self.frontend.package_binds_name(package, name)
    }

    pub(super) fn import_top_level(self, alias: AliasNode<'_>) -> Vec<usize> {
        self.frontend.import_top_level(self.ctx, alias.handle())
    }

    pub(super) fn import_alias(self, alias: AliasNode<'_>) -> Vec<usize> {
        self.frontend.import_alias(self.ctx, alias.handle())
    }

    pub(super) fn import_from(self, import: ImportFromNode<'_>) -> Vec<usize> {
        self.frontend.import_from(self.ctx, import.handle())
    }

    pub(super) fn import_from_alias(
        self,
        import: ImportFromNode<'_>,
        alias: AliasNode<'_>,
    ) -> Vec<usize> {
        self.frontend
            .import_from_alias(self.ctx, import.handle(), alias.handle())
    }

    pub(super) fn source_index(self, import: ImportFromNode<'_>) -> Option<usize> {
        self.frontend.source_index(self.ctx, import.handle())
    }

    pub(super) fn imports_type_checking(
        self,
        import: ImportFromNode<'_>,
        alias: AliasNode<'_>,
    ) -> bool {
        self.frontend
            .imports_type_checking(self.ctx, import.handle(), alias.handle())
    }

    pub(super) fn annotations_evaluated(self, python: HirPythonVersion) -> bool {
        self.frontend.annotations_evaluated(self.ctx, python)
    }

    pub(super) fn is_module_level(self, name: NameNode<'_>) -> bool {
        self.frontend.is_module_level(self.ctx, name.handle())
    }

    pub(super) fn function_free_names(self, def: FunctionDefNode<'_>) -> Vec<String> {
        self.frontend.function_free_names(self.ctx, def.handle())
    }

    pub(super) fn function_defers(self, def: FunctionDefNode<'_>) -> bool {
        self.frontend.function_defers(self.ctx, def.handle())
    }

    pub(super) fn function_role(self, defining: usize, def: FunctionDefNode<'_>) -> Role {
        self.frontend
            .function_role(self.ctx, defining, def.handle())
    }

    pub(super) fn function_has_descriptor(self, def: FunctionDefNode<'_>) -> bool {
        self.frontend
            .function_has_descriptor(self.ctx, def.handle())
    }

    pub(super) fn function_returns_none(self, def: FunctionDefNode<'_>) -> bool {
        self.frontend.function_returns_none(self.ctx, def.handle())
    }

    pub(super) fn function_yields(self, def: FunctionDefNode<'_>) -> bool {
        self.frontend.function_yields(self.ctx, def.handle())
    }

    pub(super) fn function_returns_value(self, def: FunctionDefNode<'_>) -> bool {
        self.frontend.function_returns_value(self.ctx, def.handle())
    }

    pub(super) fn function_always_returns(self, def: FunctionDefNode<'_>) -> bool {
        self.frontend
            .function_always_returns(self.ctx, def.handle())
    }

    pub(super) fn function_declared_globals(self, def: FunctionDefNode<'_>) -> HashSet<String> {
        self.frontend
            .function_declared_globals(self.ctx, def.handle())
    }

    pub(super) fn function_stores_name(self, def: FunctionDefNode<'_>, name: &str) -> bool {
        self.frontend
            .function_stores_name(self.ctx, def.handle(), name)
    }

    pub(super) fn lambda_unfixed(self, lambda: LambdaNode<'_>) -> Option<NameNode<'a>> {
        self.frontend
            .lambda_unfixed(self.ctx, lambda.handle())
            .map(|h| self.syntax.name(h))
    }

    pub(super) fn lambda_walrus_targets(self, lambda: LambdaNode<'_>) -> Vec<String> {
        self.frontend
            .lambda_walrus_targets(self.ctx, lambda.handle())
    }

    pub(super) fn generator_shared_reads(self, generator: GeneratorNode<'_>) -> Vec<NameNode<'a>> {
        self.frontend
            .generator_shared_reads(self.ctx, generator.handle())
            .into_iter()
            .map(|h| self.syntax.name(h))
            .collect()
    }

    pub(super) fn awaits_in(
        self,
        generators: &[ComprehensionNode<'_>],
        elements: &[ExprNode<'_>],
    ) -> bool {
        let g: Vec<_> = generators.iter().map(|n| n.handle()).collect();
        let e: Vec<_> = elements.iter().map(|n| n.handle()).collect();
        self.frontend.awaits_in(self.ctx, &g, &e)
    }

    pub(super) fn is_steady_binding(self, bindings: &[NameHandle], name: NameNode<'_>) -> bool {
        self.frontend
            .is_steady_binding(self.ctx, bindings, name.handle())
    }

    pub(super) fn assert_passes(self, assert: AssertNode<'_>) -> bool {
        self.frontend.assert_passes(self.ctx, assert.handle())
    }

    pub(super) fn expr_is_false(self, expr: ExprNode<'_>) -> bool {
        self.frontend.expr_is_false(self.ctx, expr.handle())
    }

    pub(super) fn clauses_diverge(self, clauses: TryNode<'_>) -> bool {
        self.frontend.clauses_diverge(self.ctx, clauses.handle())
    }

    pub(super) fn stmt_slice_runs(self, stmts: StmtSliceNode<'_>) -> bool {
        self.frontend.stmt_slice_runs(self.ctx, stmts.handle())
    }

    pub(super) fn stmt_slice_deletions(self, stmts: StmtSliceNode<'_>) -> HashSet<String> {
        self.frontend.stmt_slice_deletions(self.ctx, stmts.handle())
    }

    pub(super) fn try_pre_finally_deletions(self, clauses: TryNode<'_>) -> Vec<String> {
        self.frontend
            .try_pre_finally_deletions(self.ctx, clauses.handle())
    }

    pub(super) fn with_diverges_within(
        self,
        statement: WithNode<'_>,
        rest: &[WithItemNode<'_>],
    ) -> bool {
        let items: Vec<_> = rest.iter().map(|i| i.handle()).collect();
        self.frontend
            .with_diverges_within(self.ctx, statement.handle(), &items)
    }

    pub(super) fn manager_suppresses(self, expr: ExprNode<'_>, is_async: bool) -> bool {
        self.frontend
            .manager_suppresses(self.ctx, expr.handle(), is_async)
    }

    pub(super) fn loop_deletions(
        self,
        body: StmtSliceNode<'_>,
    ) -> (HashSet<String>, HashSet<String>) {
        self.frontend.loop_deletions(self.ctx, body.handle())
    }

    pub(super) fn named_bound(self, expr: ExprNode<'_>, outcome: Option<bool>) -> HashSet<String> {
        self.frontend.named_bound(self.ctx, expr.handle(), outcome)
    }

    pub(super) fn stored_names(self, stmt: StmtNode<'_>) -> Vec<String> {
        self.frontend.stored_names(self.ctx, stmt.handle())
    }

    pub(super) fn stmt_is_gated(self, stmt: StmtNode<'_>, gated: &[Span]) -> bool {
        self.frontend.stmt_is_gated(self.ctx, stmt.handle(), gated)
    }

    pub(super) fn header_target_names(self, stmt: StmtNode<'_>) -> Vec<String> {
        self.frontend.header_target_names(self.ctx, stmt.handle())
    }

    pub(super) fn is_unreachable(self, range: Span) -> bool {
        self.frontend.is_unreachable(self.ctx, range)
    }

    pub(super) fn named_exceptions(self, classes: ExprNode<'_>) -> Vec<ExprNode<'a>> {
        self.frontend
            .named_exceptions(self.ctx, classes.handle())
            .into_iter()
            .map(|h| self.syntax.expr(h))
            .collect()
    }

    pub(super) fn accepts_name(
        self,
        definer: usize,
        def: FunctionDefNode<'_>,
        owner: usize,
    ) -> bool {
        self.frontend
            .accepts_name(self.ctx, definer, def.handle(), owner)
    }

    pub(super) fn method_role_of(self, class: usize, def: FunctionDefNode<'_>) -> (String, Role) {
        self.frontend.method_role_of(self.ctx, class, def.handle())
    }

    pub(super) fn names_class_statically(self, expr: ExprNode<'_>) -> bool {
        self.frontend
            .names_class_statically(self.ctx, expr.handle())
    }

    pub(super) fn names_class_parameter(self, name: NameNode<'_>, range: Span) -> bool {
        self.frontend
            .names_class_parameter(self.ctx, name.handle(), range)
    }

    pub(super) fn can_read_class_parameter(
        self,
        name: NameNode<'_>,
        param_name: &str,
        range: Span,
    ) -> bool {
        self.frontend
            .can_read_class_parameter(self.ctx, name.handle(), param_name, range)
    }

    pub(super) fn is_generic_base(self, expr: ExprNode<'_>) -> bool {
        self.frontend.is_generic_base(self.ctx, expr.handle())
    }

    pub(super) fn is_plain_class_attribute(self, class: usize, name: &str) -> bool {
        self.frontend
            .is_plain_class_attribute(self.ctx, class, name)
    }

    pub(super) fn dataclass_container(self, expr: ExprNode<'_>) -> Option<&'static str> {
        self.frontend.dataclass_container(self.ctx, expr.handle())
    }

    pub(super) fn pattern_capture_type(self, name: &str, range: Span) -> RustType {
        self.frontend.pattern_capture_type(self.ctx, name, range)
    }

    pub(super) fn pattern_captures(self, pattern: PatternNode<'_>) -> Vec<(String, Span)> {
        self.frontend.pattern_captures(self.ctx, pattern.handle())
    }

    pub(super) fn class_pattern_is_builtin(self, cls: ExprNode<'_>) -> bool {
        self.frontend
            .class_pattern_is_builtin(self.ctx, cls.handle())
    }

    pub(super) fn class_pattern_attributes(
        self,
        class: usize,
        pattern: MatchClassNode<'_>,
    ) -> Result<Vec<(String, PatternNode<'a>)>> {
        Ok(self
            .frontend
            .class_pattern_attributes(self.ctx, class, pattern.handle())?
            .into_iter()
            .map(|(n, h)| (n, self.syntax.pattern(h)))
            .collect())
    }

    pub(super) fn class_pattern_keywords(
        self,
        pattern: MatchClassNode<'_>,
    ) -> Vec<(String, PatternNode<'a>)> {
        self.frontend
            .class_pattern_keywords(self.ctx, pattern.handle())
            .into_iter()
            .map(|(n, h)| (n, self.syntax.pattern(h)))
            .collect()
    }
}
