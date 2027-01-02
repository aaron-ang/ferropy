//! Shrunk, cohesive frontend query traits implemented by the Python (`ty`/`ruff`)
//! frontend and consumed by `ferropy-codegen`.
//!
//! Pure AST inspection lives on [`crate::syntax::SyntaxArena`] (0 trait methods)
//! and pure program/class metadata lives on [`crate::metadata::ProgramMeta`] /
//! [`crate::metadata::ClassTable`] (0 trait methods). Only genuine semantic
//! queries that depend on `ty` or Python stdlib tables live on [`Frontend`].

use std::collections::{HashMap, HashSet};

use anyhow::Result;

use crate::builtins::Builtin;
use crate::decl::{HirFunction, HirModule};
use crate::dunder::Dunder;
use crate::handles::{
    AliasHandle, AssertHandle, AttrHandle, CallHandle, ComprehensionHandle, DecoratorHandle,
    ExprHandle, FunctionDefHandle, GeneratorHandle, ImportFromHandle, LambdaHandle,
    MatchClassHandle, NameHandle, PatternHandle, StmtHandle, StmtSliceHandle, SubscriptHandle,
    TryHandle, WithHandle, WithItemHandle,
};
use crate::library::Function;
use crate::ops::{HirCmpOp, HirPythonVersion};
use crate::query::{
    Admitted, AsyncKind, BuiltinClass, ContainerKind, FunctionRead, HirBinding, HirProbeCandidate,
    ImportFromAliasPlan, ImportRejection, IterForm, OperatorAttempt, OperatorOperation,
    OrderRejection, OrderSource, ProjectionError, QueryContext, Reads, ResolvedCapture, Role,
    Source, Taken, TypedNode,
};
use crate::rust_type::{Receivers, RustType};
use crate::span::{Offset, Span};

/// Type inference, dynamic (`Any`) use, and conversion queries backed by `ty`.
pub trait TypeQueries {
    /// Return the native [`RustType`] of `node`.
    ///
    /// # Errors
    /// Returns an error if `ty` cannot infer a supported native type for `node`.
    fn ty(&self, ctx: QueryContext, node: TypedNode) -> Result<RustType>;
    /// Lower a parameter annotation to its native [`RustType`], preserving
    /// borrowed `Callable` signatures.
    ///
    /// # Errors
    /// Returns an error if the annotation type is unsupported.
    fn annotation_type(&self, ctx: QueryContext, annotation: ExprHandle) -> Result<RustType>;
    fn python_type(&self, ctx: QueryContext, node: TypedNode) -> String;
    fn is_never(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn is_valued_type(&self, name: &str) -> bool;
    fn holds_only_objects(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn admitted(&self, ctx: QueryContext, node: TypedNode, exclude_none: bool) -> Option<Admitted>;
    fn has_dynamic_use(&self, ctx: QueryContext, range: Span) -> bool;
    /// Return the narrowed target type for a dynamic (`Any`) expression at `range`.
    ///
    /// # Errors
    /// Returns an error if the dynamic target type is unsupported.
    fn dynamic_target(
        &self,
        ctx: QueryContext,
        range: Span,
    ) -> Result<Option<(RustType, Option<Admitted>)>>;
    /// Return the native type and admitted conversions of attribute `name` on `concrete`.
    ///
    /// # Errors
    /// Returns an error if the attribute's type is unsupported.
    fn held_attribute_type(
        &self,
        ctx: QueryContext,
        concrete: usize,
        name: &str,
    ) -> Result<(RustType, Option<Admitted>)>;
    fn fold_kinds(&self, ctx: QueryContext, call: CallHandle) -> Option<Vec<RustType>>;
    fn returns_none(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool;
    fn member_objects(&self, ctx: QueryContext, expr: ExprHandle) -> Option<Receivers>;
    fn is_function_literal(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn specializes(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn builtin_method_args(&self, ctx: QueryContext, attr: AttrHandle) -> Option<Taken>;
    fn exact_class(&self, ctx: QueryContext, expr: ExprHandle) -> Option<usize>;
    fn held_class(&self, ctx: QueryContext, expr: ExprHandle) -> Option<Vec<usize>>;
    fn enumeration_of(&self, ctx: QueryContext, expr: ExprHandle) -> Option<usize>;
}

/// Builtin, import, library, and symbol-resolution queries.
pub trait SymbolQueries {
    fn is_python_builtin(&self, name: &str, minor: u8) -> bool;
    fn named_builtin(&self, ctx: QueryContext, expr: ExprHandle) -> Option<Builtin>;
    fn is_builtin(&self, ctx: QueryContext, expr: ExprHandle, name: &str) -> bool;
    fn builtin_class(&self, ctx: QueryContext, expr: ExprHandle) -> Option<&'static str>;
    fn builtin_class_info(
        &self,
        ctx: QueryContext,
        expr: ExprHandle,
    ) -> Option<(BuiltinClass, bool, bool)>;
    fn aliased_builtin_class_info(
        &self,
        ctx: QueryContext,
        expr: ExprHandle,
    ) -> Option<(BuiltinClass, bool, bool)>;
    fn is_aliased_builtin(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn builtin_class_method(&self, ctx: QueryContext, callee: ExprHandle, class_name: &str)
    -> bool;
    fn is_super(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn is_str_class_method(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn is_param_spec_attribute(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn is_object_setattr(&self, ctx: QueryContext, func: ExprHandle) -> bool;

    fn binding(&self, module: usize, name: &str) -> HirBinding;
    fn names_alias(&self, module: usize, name: &str) -> bool;
    fn binding_callable_name(&self, module: usize, name: &str) -> Option<(usize, String)>;
    fn library_function(&self, ctx: QueryContext, func: ExprHandle) -> Option<&'static Function>;
    fn library_module_of(&self, ctx: QueryContext, expr: ExprHandle) -> Option<String>;
    fn is_builtin_method(&self, ctx: QueryContext, receiver: RustType, attr: AttrHandle) -> bool;
    fn async_operation(
        &self,
        ctx: QueryContext,
        call: CallHandle,
    ) -> Option<(AsyncKind, ExprHandle, Vec<ExprHandle>)>;
    fn names_function(&self, ctx: QueryContext, name: NameHandle) -> bool;
    fn function_read(&self, ctx: QueryContext, expr: ExprHandle) -> FunctionRead;
    fn reads_overload(&self, ctx: QueryContext, name: NameHandle) -> bool;
    fn is_overload_def(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool;
    fn is_decorated_def(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool;
    fn running_decorators(&self, ctx: QueryContext, def: FunctionDefHandle)
    -> Vec<DecoratorHandle>;
    fn is_marker_decorator(&self, ctx: QueryContext, decorator: DecoratorHandle) -> bool;
    fn reads_alias_name(&self, ctx: QueryContext, name: NameHandle) -> bool;
    fn is_implicit(&self, ctx: QueryContext, name: NameHandle) -> bool;
    fn is_implicit_name(&self, ctx: QueryContext, name: NameHandle) -> bool;
    fn is_final(&self, ctx: QueryContext, name: NameHandle) -> bool;
    fn is_overloaded(&self, module: usize, name: &str) -> bool;
    fn is_overloaded_method(&self, module: usize, owner: usize, name: &str) -> bool;
    fn is_descriptor_def(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool;
    fn module_of(&self, ctx: QueryContext, expr: ExprHandle) -> Option<usize>;
    fn package_binds_name(&self, package: usize, name: &str) -> bool;

    fn early_bindings(
        &self,
        module: usize,
        hir_module: &HirModule,
    ) -> (HashSet<String>, HashMap<String, Vec<String>>);
    fn import_top_level(&self, ctx: QueryContext, alias: AliasHandle) -> Vec<usize>;
    fn import_alias(&self, ctx: QueryContext, alias: AliasHandle) -> Vec<usize>;
    fn import_from(&self, ctx: QueryContext, import: ImportFromHandle) -> Vec<usize>;
    fn import_from_alias(
        &self,
        ctx: QueryContext,
        import: ImportFromHandle,
        alias: AliasHandle,
    ) -> Vec<usize>;
    fn import_source(&self, module: usize, name: Option<&str>, level: u32) -> Source;
    fn source_index(&self, ctx: QueryContext, import: ImportFromHandle) -> Option<usize>;
    fn imports_type_checking(
        &self,
        ctx: QueryContext,
        import: ImportFromHandle,
        alias: AliasHandle,
    ) -> bool;
    /// Plan how to emit an alias in `from ... import ...`.
    ///
    /// # Errors
    /// Returns an [`ImportRejection`] if the alias uses an unsupported import form.
    fn plan_import_from_alias(
        &self,
        ctx: QueryContext,
        import: ImportFromHandle,
        source: Option<usize>,
        alias: AliasHandle,
        stores_value: bool,
        block_function: bool,
    ) -> Result<ImportFromAliasPlan, ImportRejection>;
    /// Check whether re-exporting `name` from `module` is supported.
    ///
    /// # Errors
    /// Returns an [`ImportRejection`] if the re-export is unsupported.
    fn check_reexport(
        &self,
        ctx: QueryContext,
        module: usize,
        name: &str,
        range: Span,
    ) -> Result<(), ImportRejection>;
    fn reads_member(&self, ctx: QueryContext, name: NameHandle) -> bool;
    fn is_type_parameter(&self, ctx: QueryContext, name: NameHandle) -> bool;
    fn submodule_imported_on_all_paths(
        &self,
        ctx: QueryContext,
        base: NameHandle,
        dotted: &str,
    ) -> bool;
    /// Resolve a direct call to an imported function.
    ///
    /// # Errors
    /// Returns an [`ImportRejection`] if the imported callable cannot be resolved natively.
    fn resolve_imported_function(
        &self,
        ctx: QueryContext,
        call_range: Span,
        name: NameHandle,
        verb: &str,
    ) -> Result<Option<(usize, String)>, ImportRejection>;
}

/// Function, closure, control-flow, exception, and diagnostic recovery queries.
pub trait ScopeQueries {
    fn location(&self, ctx: QueryContext, offset: Offset) -> String;
    fn annotations_evaluated(&self, ctx: QueryContext, python: HirPythonVersion) -> bool;
    fn is_module_level(&self, ctx: QueryContext, name: NameHandle) -> bool;

    fn function_free_names(&self, ctx: QueryContext, def: FunctionDefHandle) -> Vec<String>;
    fn function_defers(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool;
    fn function_role(&self, ctx: QueryContext, defining: usize, def: FunctionDefHandle) -> Role;
    fn function_has_descriptor(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool;
    fn function_returns_none(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool;
    fn function_yields(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool;
    fn function_returns_value(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool;
    fn function_always_returns(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool;
    fn function_declared_globals(
        &self,
        ctx: QueryContext,
        def: FunctionDefHandle,
    ) -> HashSet<String>;
    fn function_stores_name(&self, ctx: QueryContext, def: FunctionDefHandle, name: &str) -> bool;

    fn lambda_unfixed(&self, ctx: QueryContext, lambda: LambdaHandle) -> Option<NameHandle>;
    fn lambda_walrus_targets(&self, ctx: QueryContext, lambda: LambdaHandle) -> Vec<String>;
    fn generator_shared_reads(
        &self,
        ctx: QueryContext,
        generator: GeneratorHandle,
    ) -> Vec<NameHandle>;
    fn awaits_in(
        &self,
        ctx: QueryContext,
        generators: &[ComprehensionHandle],
        elements: &[ExprHandle],
    ) -> bool;
    fn is_steady_binding(
        &self,
        ctx: QueryContext,
        bindings: &[NameHandle],
        name: NameHandle,
    ) -> bool;
    /// Resolve free captures for `nested` across its enclosing `chain`.
    ///
    /// # Errors
    /// Returns an error if a captured variable's type is unsupported.
    fn free_captures(
        &self,
        ctx: QueryContext,
        chain: &[&HirFunction],
        nested: &HirFunction,
    ) -> Result<Vec<ResolvedCapture>>;
    /// Build a direct capture fallback when a sibling function cannot be called directly.
    ///
    /// # Errors
    /// Returns an error if the captured binding's type is unsupported.
    fn fallback_direct_capture(
        &self,
        ctx: QueryContext,
        chain: &[&HirFunction],
        nested: &HirFunction,
        binder_key: &str,
        name: &str,
    ) -> Result<ResolvedCapture>;

    fn inert(&self, module: usize, stmt: StmtHandle) -> bool;
    fn call_free(&self, module: usize, stmt: StmtHandle, checked: bool, reads: Reads) -> bool;
    fn assert_passes(&self, ctx: QueryContext, assert: AssertHandle) -> bool;
    fn expr_is_false(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn clauses_diverge(&self, ctx: QueryContext, clauses: TryHandle) -> bool;
    fn stmt_slice_runs(&self, ctx: QueryContext, stmts: StmtSliceHandle) -> bool;
    fn stmt_slice_deletions(&self, ctx: QueryContext, stmts: StmtSliceHandle) -> HashSet<String>;
    fn try_pre_finally_deletions(&self, ctx: QueryContext, clauses: TryHandle) -> Vec<String>;
    fn with_diverges_within(
        &self,
        ctx: QueryContext,
        statement: WithHandle,
        rest: &[WithItemHandle],
    ) -> bool;
    fn manager_suppresses(&self, ctx: QueryContext, expr: ExprHandle, is_async: bool) -> bool;
    fn loop_deletions(
        &self,
        ctx: QueryContext,
        body: StmtSliceHandle,
    ) -> (HashSet<String>, HashSet<String>);
    fn named_bound(
        &self,
        ctx: QueryContext,
        expr: ExprHandle,
        outcome: Option<bool>,
    ) -> HashSet<String>;
    fn stored_names(&self, ctx: QueryContext, stmt: StmtHandle) -> Vec<String>;
    fn stmt_is_gated(&self, ctx: QueryContext, stmt: StmtHandle, gated: &[Span]) -> bool;
    fn header_target_names(&self, ctx: QueryContext, stmt: StmtHandle) -> Vec<String>;
    fn is_unreachable(&self, ctx: QueryContext, range: Span) -> bool;

    fn named_exceptions(&self, ctx: QueryContext, classes: ExprHandle) -> Vec<ExprHandle>;
    fn raised_anew(&self, ctx: QueryContext, expr: ExprHandle, ty: RustType) -> bool;
    fn builtin_exception_kind(
        &self,
        ctx: QueryContext,
        expr: ExprHandle,
    ) -> Option<(&'static str, bool)>;
    fn resolve_builtin_exception_alias(
        &self,
        ctx: QueryContext,
        name: ExprHandle,
    ) -> Option<(&'static str, bool)>;

    fn probe_bindings(&self, ctx: QueryContext, expr: ExprHandle) -> Vec<(String, RustType)>;
    fn enclosing_unit(&self, ctx: QueryContext, range: Span) -> Option<Span>;
    fn has_partial_types(
        &self,
        ctx: QueryContext,
        gated: &[Vec<Span>],
        undeclared: &[(usize, Span)],
        stmt: StmtHandle,
    ) -> bool;
    fn probe_candidates(
        &self,
        ctx: QueryContext,
        gated: &[Span],
        stmt: StmtHandle,
    ) -> Vec<HirProbeCandidate>;
}

/// Class hierarchy, operator dispatch, dataclass, and `match` pattern queries.
pub trait ClassAndPatternQueries {
    /// Resolve the program class that `expr` evaluates to, plus whether it is exact.
    ///
    /// # Errors
    /// Returns an error if `expr` has an unsupported class type.
    fn class_of(&self, ctx: QueryContext, expr: ExprHandle) -> Result<Option<(usize, bool)>>;
    fn is_subclass_of(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn may_hold_enum(
        &self,
        ctx: QueryContext,
        constructed: &HashSet<usize>,
        function: ExprHandle,
    ) -> bool;
    fn accepts_name(
        &self,
        ctx: QueryContext,
        definer: usize,
        def: FunctionDefHandle,
        owner: usize,
    ) -> bool;
    fn method_role_of(
        &self,
        ctx: QueryContext,
        class: usize,
        def: FunctionDefHandle,
    ) -> (String, Role);
    fn names_class_statically(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn names_class_parameter(&self, ctx: QueryContext, name: NameHandle, range: Span) -> bool;
    fn can_read_class_parameter(
        &self,
        ctx: QueryContext,
        name: NameHandle,
        param_name: &str,
        range: Span,
    ) -> bool;
    fn is_generic_base(&self, ctx: QueryContext, expr: ExprHandle) -> bool;
    fn class_attribute_rust_type(
        &self,
        ctx: QueryContext,
        class: usize,
        name: &str,
    ) -> Option<Result<RustType>>;
    fn is_plain_class_attribute(&self, ctx: QueryContext, class: usize, name: &str) -> bool;
    fn dataclass_container(&self, ctx: QueryContext, expr: ExprHandle) -> Option<&'static str>;
    fn operator_attempts(
        &self,
        op: OperatorOperation,
        left: Option<usize>,
        right: Option<usize>,
    ) -> Vec<OperatorAttempt>;
    fn unary_operator_attempt(&self, dunder: Dunder, concrete: usize) -> Option<OperatorAttempt>;

    fn pattern_capture_type(&self, ctx: QueryContext, name: &str, range: Span) -> RustType;
    fn pattern_captures(&self, ctx: QueryContext, pattern: PatternHandle) -> Vec<(String, Span)>;
    fn class_pattern_is_builtin(&self, ctx: QueryContext, cls: ExprHandle) -> bool;
    /// Resolve positional and keyword attribute patterns for a class pattern.
    ///
    /// # Errors
    /// Returns an error if `__match_args__` cannot be resolved.
    fn class_pattern_attributes(
        &self,
        ctx: QueryContext,
        class: usize,
        pattern: MatchClassHandle,
    ) -> Result<Vec<(String, PatternHandle)>>;
    fn class_pattern_keywords(
        &self,
        ctx: QueryContext,
        pattern: MatchClassHandle,
    ) -> Vec<(String, PatternHandle)>;
}

/// Iteration, container projection, and ordering protocol queries.
pub trait CollectionQueries {
    fn iter_form(&self, ctx: QueryContext, iterable: ExprHandle) -> IterForm;
    fn iter_item_type(&self, ctx: QueryContext, iterable: ExprHandle) -> RustType;

    /// Validate an attribute projection target.
    ///
    /// # Errors
    /// Returns a [`ProjectionError`] if the projection is unsupported.
    fn proj_check_attribute(
        &self,
        ctx: QueryContext,
        attr: AttrHandle,
    ) -> Result<(), ProjectionError>;
    /// Validate a projection origin expression.
    ///
    /// # Errors
    /// Returns a [`ProjectionError`] if the origin is unsupported.
    fn proj_check_origin(&self, ctx: QueryContext, expr: ExprHandle)
    -> Result<(), ProjectionError>;
    /// Validate a subscript item projection.
    ///
    /// # Errors
    /// Returns a [`ProjectionError`] if the item projection is unsupported.
    fn proj_check_item(
        &self,
        ctx: QueryContext,
        item: SubscriptHandle,
    ) -> Result<(), ProjectionError>;
    /// Resolve the mutable item type of a container expression.
    ///
    /// # Errors
    /// Returns a [`ProjectionError`] if the item type cannot be resolved.
    fn proj_mutable_item_type(
        &self,
        ctx: QueryContext,
        receiver: ExprHandle,
        container: RustType,
    ) -> Result<RustType, ProjectionError>;
    /// Resolve the item type of a union container expression.
    ///
    /// # Errors
    /// Returns a [`ProjectionError`] if the item type cannot be resolved.
    fn proj_union_item_type(
        &self,
        ctx: QueryContext,
        container: ExprHandle,
        item: Option<(SubscriptHandle, bool)>,
        inferred: RustType,
    ) -> Result<RustType, ProjectionError>;
    /// Resolve the key type of a dict receiver expression.
    ///
    /// # Errors
    /// Returns a [`ProjectionError`] if the key type cannot be resolved.
    fn proj_dict_key_type(
        &self,
        ctx: QueryContext,
        receiver: ExprHandle,
    ) -> Result<RustType, ProjectionError>;
    /// Resolve a generic type argument at `position` of a container expression.
    ///
    /// # Errors
    /// Returns a [`ProjectionError`] if the type argument cannot be resolved.
    fn proj_type_argument(
        &self,
        ctx: QueryContext,
        receiver: ExprHandle,
        container: ContainerKind,
        position: usize,
    ) -> Result<RustType, ProjectionError>;

    fn order_joined_rust_type(&self, ctx: QueryContext, source: &OrderSource) -> RustType;
    /// Verify that all elements in `source` support ordering.
    ///
    /// # Errors
    /// Returns an [`OrderRejection`] if any element is not orderable.
    fn order_check_ordered(
        &self,
        ctx: QueryContext,
        source: &OrderSource,
        call: CallHandle,
        name: &str,
        iterable: ExprHandle,
    ) -> Result<(), OrderRejection>;
    fn order_orders_builtin_keys(
        &self,
        ctx: QueryContext,
        source: &OrderSource,
        key: ExprHandle,
        returns: RustType,
    ) -> bool;
    /// Verify that an ordering call's arguments support ordering.
    ///
    /// # Errors
    /// Returns an [`OrderRejection`] if ordering is unsupported.
    fn order_check_value(
        &self,
        ctx: QueryContext,
        source: &OrderSource,
        function: ExprHandle,
        name: &str,
        single: bool,
    ) -> Result<(), OrderRejection>;
    /// Verify that `left <op> right` supports ordering.
    ///
    /// # Errors
    /// Returns an [`OrderRejection`] if the pair is not orderable.
    fn order_check_pair(
        &self,
        ctx: QueryContext,
        op: HirCmpOp,
        left: ExprHandle,
        right: ExprHandle,
    ) -> Result<(), OrderRejection>;
    /// Verify that a dataclass field annotation supports ordering.
    ///
    /// # Errors
    /// Returns an [`OrderRejection`] if the field type is not orderable.
    fn order_check_field(
        &self,
        ctx: QueryContext,
        op: HirCmpOp,
        annotation: ExprHandle,
    ) -> Result<(), OrderRejection>;
    /// Verify that a `key=` function's return type supports ordering.
    ///
    /// # Errors
    /// Returns an [`OrderRejection`] if the key return type is not orderable.
    fn order_check_key_return(
        &self,
        ctx: QueryContext,
        call: CallHandle,
        key: ExprHandle,
        name: &str,
    ) -> Result<(), OrderRejection>;
    fn ordering_function(&self, ctx: QueryContext, function: ExprHandle) -> Option<&'static str>;
}

/// Unified semantic query boundary between `ferropy-codegen` and any Python
/// frontend (`ty`/`ruff`).
pub trait Frontend:
    TypeQueries + SymbolQueries + ScopeQueries + ClassAndPatternQueries + CollectionQueries
{
}

impl<T> Frontend for T where
    T: TypeQueries + SymbolQueries + ScopeQueries + ClassAndPatternQueries + CollectionQueries
{
}
