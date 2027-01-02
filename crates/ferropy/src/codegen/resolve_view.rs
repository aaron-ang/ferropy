#![allow(dead_code, clippy::unused_self)]
//! Ergonomic query view over [`ferropy_hir::frontend::Frontend`] and
//! [`ferropy_hir::syntax::SyntaxArena`] used inside `codegen/`.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use ferropy_hir::builtins::Builtin;
use ferropy_hir::decl::{HirFunction, HirModule};
use ferropy_hir::frontend::Frontend;
use ferropy_hir::handles::{ExprHandle, NameHandle};
use ferropy_hir::library::Function;
use ferropy_hir::ops::{HirCmpOp, HirPythonVersion};
use ferropy_hir::query::{
    Admitted, AsyncKind, BuiltinClass, ContainerKind, FunctionRead, HirBinding, HirProbeCandidate,
    ImportFromAliasPlan, ImportRejection, IterForm, OperatorAttempt, OperatorOperation,
    OrderRejection, OrderSource, ProjectionError, QueryContext, Reads, ResolvedCapture, Role,
    Source, Taken, TypedNode,
};
use ferropy_hir::rust_type::{Receivers, RustType};
use ferropy_hir::span::{Offset, Span};
use ferropy_hir::syntax::{
    AliasNode, AssertNode, AttrNode, CallNode, ClassDefNode, ComprehensionNode, DecoratorNode,
    ExprNode, FunctionDefNode, GeneratorNode, ImportFromNode, LambdaNode, MatchClassNode, NameNode,
    PatternNode, StmtNode, StmtSliceNode, SubscriptNode, SyntaxArena, TryNode, WithItemNode,
    WithNode,
};

/// Lightweight, `'db`-free query handle passed through code generation.
#[derive(Clone, Copy)]
pub(super) struct ResolveView<'a> {
    pub(super) frontend: &'a dyn Frontend,
    pub(super) ctx: QueryContext,
    pub(super) syntax: &'a SyntaxArena,
    pub(super) python: HirPythonVersion,
}

impl<'a> ResolveView<'a> {
    pub(super) fn location(self, offset: Offset) -> String {
        self.frontend.location(self.ctx, offset)
    }

    pub(super) fn python(self) -> HirPythonVersion {
        self.python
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

    pub(super) fn admitted(self, expr: ExprNode<'_>) -> Option<Admitted> {
        self.frontend.admitted(self.ctx, expr.into(), false)
    }

    pub(super) fn admitted_excluding_none(self, node: impl Into<TypedNode>) -> Option<Admitted> {
        self.frontend.admitted(self.ctx, node.into(), true)
    }

    pub(super) fn has_dynamic_use(self, range: Span) -> bool {
        self.frontend.has_dynamic_use(self.ctx, range)
    }

    pub(super) fn dynamic_target(
        self,
        range: Span,
    ) -> Result<Option<(RustType, Option<Admitted>)>> {
        self.frontend.dynamic_target(self.ctx, range)
    }

    pub(super) fn held_attribute_type(
        self,
        concrete: usize,
        name: &str,
    ) -> Result<(RustType, Option<Admitted>)> {
        self.frontend.held_attribute_type(self.ctx, concrete, name)
    }

    pub(super) fn fold_kinds(self, call: CallNode<'_>) -> Option<Vec<RustType>> {
        self.frontend.fold_kinds(self.ctx, call.handle())
    }

    pub(super) fn returns_none(self, def: FunctionDefNode<'_>) -> bool {
        self.frontend.returns_none(self.ctx, def.handle())
    }

    pub(super) fn member_objects(self, expr: ExprNode<'_>) -> Option<Receivers> {
        self.frontend.member_objects(self.ctx, expr.handle())
    }

    pub(super) fn is_function_literal(self, expr: ExprNode<'_>) -> bool {
        self.frontend.is_function_literal(self.ctx, expr.handle())
    }

    pub(super) fn specializes(self, expr: ExprNode<'_>) -> bool {
        self.frontend.specializes(self.ctx, expr.handle())
    }

    pub(super) fn builtin_method_args(self, attr: AttrNode<'_>) -> Option<Taken> {
        self.frontend.builtin_method_args(self.ctx, attr.handle())
    }

    pub(super) fn exact_class(self, expr: ExprNode<'_>) -> Option<usize> {
        self.frontend.exact_class(self.ctx, expr.handle())
    }

    pub(super) fn held_class(self, expr: ExprNode<'_>) -> Option<Vec<usize>> {
        self.frontend.held_class(self.ctx, expr.handle())
    }

    pub(super) fn enumeration_of(self, expr: ExprNode<'_>) -> Option<usize> {
        self.frontend.enumeration_of(self.ctx, expr.handle())
    }

    pub(super) fn is_python_builtin(self, name: &str, minor: u8) -> bool {
        self.frontend.is_python_builtin(name, minor)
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

    pub(super) fn builtin_class_method(self, callee: ExprNode<'_>, class_name: &str) -> bool {
        self.frontend
            .builtin_class_method(self.ctx, callee.handle(), class_name)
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

    pub(super) fn binding(self, module: usize, name: &str) -> HirBinding {
        self.frontend.binding(module, name)
    }

    pub(super) fn names_alias(self, module: usize, name: &str) -> bool {
        self.frontend.names_alias(module, name)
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

    pub(super) fn early_bindings(
        self,
        module: usize,
        hir_module: &HirModule,
    ) -> (HashSet<String>, HashMap<String, Vec<String>>) {
        self.frontend.early_bindings(module, hir_module)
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

    pub(super) fn import_source(self, module: usize, name: Option<&str>, level: u32) -> Source {
        self.frontend.import_source(module, name, level)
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

    pub(super) fn plan_import_from_alias(
        self,
        import: ImportFromNode<'_>,
        source: Option<usize>,
        alias: AliasNode<'_>,
        stores_value: bool,
        block_function: bool,
    ) -> Result<ImportFromAliasPlan, ImportRejection> {
        self.frontend.plan_import_from_alias(
            self.ctx,
            import.handle(),
            source,
            alias.handle(),
            stores_value,
            block_function,
        )
    }

    pub(super) fn check_reexport(
        self,
        module: usize,
        name: &str,
        range: Span,
    ) -> Result<(), ImportRejection> {
        self.frontend.check_reexport(self.ctx, module, name, range)
    }

    pub(super) fn reads_member(self, name: NameNode<'_>) -> bool {
        self.frontend.reads_member(self.ctx, name.handle())
    }

    pub(super) fn is_type_parameter(self, name: NameNode<'_>) -> bool {
        self.frontend.is_type_parameter(self.ctx, name.handle())
    }

    pub(super) fn submodule_imported_on_all_paths(self, base: NameNode<'_>, dotted: &str) -> bool {
        self.frontend
            .submodule_imported_on_all_paths(self.ctx, base.handle(), dotted)
    }

    pub(super) fn resolve_imported_function(
        self,
        call_range: Span,
        name: NameNode<'_>,
        verb: &str,
    ) -> Result<Option<(usize, String)>, ImportRejection> {
        self.frontend
            .resolve_imported_function(self.ctx, call_range, name.handle(), verb)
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

    pub(super) fn free_captures(
        self,
        chain: &[&HirFunction],
        nested: &HirFunction,
    ) -> Result<Vec<ResolvedCapture>> {
        self.frontend.free_captures(self.ctx, chain, nested)
    }

    pub(super) fn fallback_direct_capture(
        self,
        chain: &[&HirFunction],
        nested: &HirFunction,
        binder_key: &str,
        name: &str,
    ) -> Result<ResolvedCapture> {
        self.frontend
            .fallback_direct_capture(self.ctx, chain, nested, binder_key, name)
    }

    pub(super) fn inert(self, module: usize, stmt: StmtNode<'_>) -> bool {
        self.frontend.inert(module, stmt.handle())
    }

    pub(super) fn call_free(
        self,
        module: usize,
        stmt: StmtNode<'_>,
        checked: bool,
        reads: Reads,
    ) -> bool {
        self.frontend
            .call_free(module, stmt.handle(), checked, reads)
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

    pub(super) fn raised_anew(self, expr: ExprNode<'_>, ty: RustType) -> bool {
        self.frontend.raised_anew(self.ctx, expr.handle(), ty)
    }

    pub(super) fn builtin_exception_kind(self, expr: ExprNode<'_>) -> Option<(&'static str, bool)> {
        self.frontend
            .builtin_exception_kind(self.ctx, expr.handle())
    }

    pub(super) fn resolve_builtin_exception_alias(
        self,
        name: ExprNode<'_>,
    ) -> Option<(&'static str, bool)> {
        self.frontend
            .resolve_builtin_exception_alias(self.ctx, name.handle())
    }

    pub(super) fn probe_bindings(self, expr: ExprNode<'_>) -> Vec<(String, RustType)> {
        self.frontend.probe_bindings(self.ctx, expr.handle())
    }

    pub(super) fn enclosing_unit(self, range: Span) -> Option<Span> {
        self.frontend.enclosing_unit(self.ctx, range)
    }

    pub(super) fn has_partial_types(
        self,
        gated: &[Vec<Span>],
        undeclared: &[(usize, Span)],
        stmt: StmtNode<'_>,
    ) -> bool {
        self.frontend
            .has_partial_types(self.ctx, gated, undeclared, stmt.handle())
    }

    pub(super) fn probe_candidates(
        self,
        gated: &[Span],
        stmt: StmtNode<'_>,
    ) -> Vec<HirProbeCandidate> {
        self.frontend
            .probe_candidates(self.ctx, gated, stmt.handle())
    }

    pub(super) fn class_of(self, expr: ExprNode<'_>) -> Result<Option<(usize, bool)>> {
        self.frontend.class_of(self.ctx, expr.handle())
    }

    pub(super) fn is_subclass_of(self, expr: ExprNode<'_>) -> bool {
        self.frontend.is_subclass_of(self.ctx, expr.handle())
    }

    pub(super) fn may_hold_enum(
        self,
        constructed: &HashSet<usize>,
        function: ExprNode<'_>,
    ) -> bool {
        self.frontend
            .may_hold_enum(self.ctx, constructed, function.handle())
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

    pub(super) fn class_attribute_rust_type(
        self,
        class: usize,
        name: &str,
    ) -> Option<Result<RustType>> {
        self.frontend
            .class_attribute_rust_type(self.ctx, class, name)
    }

    pub(super) fn is_plain_class_attribute(self, class: usize, name: &str) -> bool {
        self.frontend
            .is_plain_class_attribute(self.ctx, class, name)
    }

    pub(super) fn dataclass_container(self, expr: ExprNode<'_>) -> Option<&'static str> {
        self.frontend.dataclass_container(self.ctx, expr.handle())
    }

    pub(super) fn operator_attempts(
        self,
        op: OperatorOperation,
        left: Option<usize>,
        right: Option<usize>,
    ) -> Vec<OperatorAttempt> {
        self.frontend.operator_attempts(op, left, right)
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

    pub(super) fn iter_form(self, iterable: ExprNode<'_>) -> IterForm {
        self.frontend.iter_form(self.ctx, iterable.handle())
    }

    pub(super) fn iter_item_type(self, iterable: ExprNode<'_>) -> RustType {
        self.frontend.iter_item_type(self.ctx, iterable.handle())
    }

    pub(super) fn proj_check_attribute(self, attr: AttrNode<'_>) -> Result<(), ProjectionError> {
        self.frontend.proj_check_attribute(self.ctx, attr.handle())
    }

    pub(super) fn proj_check_origin(self, expr: ExprNode<'_>) -> Result<(), ProjectionError> {
        self.frontend.proj_check_origin(self.ctx, expr.handle())
    }

    pub(super) fn proj_check_item(self, item: SubscriptNode<'_>) -> Result<(), ProjectionError> {
        self.frontend.proj_check_item(self.ctx, item.handle())
    }

    pub(super) fn proj_mutable_item_type(
        self,
        receiver: ExprNode<'_>,
        container: RustType,
    ) -> Result<RustType, ProjectionError> {
        self.frontend
            .proj_mutable_item_type(self.ctx, receiver.handle(), container)
    }

    pub(super) fn proj_union_item_type(
        self,
        container: ExprNode<'_>,
        item: Option<(SubscriptNode<'_>, bool)>,
        inferred: RustType,
    ) -> Result<RustType, ProjectionError> {
        self.frontend.proj_union_item_type(
            self.ctx,
            container.handle(),
            item.map(|(s, b)| (s.handle(), b)),
            inferred,
        )
    }

    pub(super) fn proj_dict_key_type(
        self,
        receiver: ExprNode<'_>,
    ) -> Result<RustType, ProjectionError> {
        self.frontend
            .proj_dict_key_type(self.ctx, receiver.handle())
    }

    pub(super) fn proj_type_argument(
        self,
        receiver: ExprNode<'_>,
        container: ContainerKind,
        position: usize,
    ) -> Result<RustType, ProjectionError> {
        self.frontend
            .proj_type_argument(self.ctx, receiver.handle(), container, position)
    }

    pub(super) fn order_items_from_nodes(self, exprs: &[ExprNode<'_>]) -> OrderSource {
        OrderSource::Exprs(exprs.iter().map(|e| e.handle()).collect())
    }

    pub(super) fn order_joined_rust_type(self, source: &OrderSource) -> RustType {
        self.frontend.order_joined_rust_type(self.ctx, source)
    }

    pub(super) fn order_check_ordered(
        self,
        source: &OrderSource,
        call: CallNode<'_>,
        name: &str,
        iterable: ExprNode<'_>,
    ) -> Result<(), OrderRejection> {
        self.frontend
            .order_check_ordered(self.ctx, source, call.handle(), name, iterable.handle())
    }

    pub(super) fn order_orders_builtin_keys(
        self,
        source: &OrderSource,
        key: ExprNode<'_>,
        returns: RustType,
    ) -> bool {
        self.frontend
            .order_orders_builtin_keys(self.ctx, source, key.handle(), returns)
    }

    pub(super) fn order_check_value(
        self,
        source: &OrderSource,
        function: ExprNode<'_>,
        name: &str,
        single: bool,
    ) -> Result<(), OrderRejection> {
        self.frontend
            .order_check_value(self.ctx, source, function.handle(), name, single)
    }

    pub(super) fn order_check_pair(
        self,
        op: HirCmpOp,
        left: ExprNode<'_>,
        right: ExprNode<'_>,
    ) -> Result<(), OrderRejection> {
        self.frontend
            .order_check_pair(self.ctx, op, left.handle(), right.handle())
    }

    pub(super) fn order_check_field(
        self,
        op: HirCmpOp,
        annotation: ExprNode<'_>,
    ) -> Result<(), OrderRejection> {
        self.frontend
            .order_check_field(self.ctx, op, annotation.handle())
    }

    pub(super) fn order_check_key_return(
        self,
        call: CallNode<'_>,
        key: ExprNode<'_>,
        name: &str,
    ) -> Result<(), OrderRejection> {
        self.frontend
            .order_check_key_return(self.ctx, call.handle(), key.handle(), name)
    }

    pub(super) fn ordering_function(self, function: ExprNode<'_>) -> Option<&'static str> {
        self.frontend.ordering_function(self.ctx, function.handle())
    }

    pub(super) fn class_defined_by(self, class: ClassDefNode<'_>) -> Option<usize> {
        let _ = self;
        // Resolved via ClassTable::defined_by(class.handle()).
        let _ = class;
        None
    }

    pub(super) fn expr_node(self, handle: ExprHandle) -> ExprNode<'a> {
        self.syntax.expr(handle)
    }
}
