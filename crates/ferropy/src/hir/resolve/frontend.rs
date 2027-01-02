//! Implementation of [`ferropy_hir::frontend::Frontend`] backed by `ty`, `ruff`,
//! [`Program`], [`Classes`], and [`NodeArena`].

use std::{
    collections::{HashMap, HashSet},
    ptr,
};

use anyhow::Result;
use ferropy_hir::builtins::Builtin;
use ferropy_hir::decl::{HirFunction, HirModule};
use ferropy_hir::dunder::Dunder;
use ferropy_hir::frontend::{
    ClassAndPatternQueries, CollectionQueries, ScopeQueries, SymbolQueries, TypeQueries,
};
use ferropy_hir::handles::{
    AliasHandle, AssertHandle, AttrHandle, CallHandle, ComprehensionHandle, DecoratorHandle,
    ExprHandle, FunctionDefHandle, GeneratorHandle, ImportFromHandle, LambdaHandle,
    MatchClassHandle, NameHandle, PatternHandle, StmtHandle, StmtSliceHandle, SubscriptHandle,
    TryHandle, WithHandle, WithItemHandle,
};
use ferropy_hir::library::Function;
use ferropy_hir::ops::{HirCmpOp, HirPythonVersion};
use ferropy_hir::query::{
    Admitted, AsyncKind, BuiltinClass, ContainerKind, FunctionRead, HirBinding, HirProbeCandidate,
    ImportFromAliasPlan, ImportRejection, IterForm, IterKind, OperatorAttempt, OperatorOperation,
    OrderRejection, OrderSource, ProjectionError, QueryContext, Reads, ResolvedCapture, Role,
    Source, Taken, TypedNode,
};
use ferropy_hir::rust_type::{Receivers, RustType};
use ferropy_hir::span::{Offset, Span};

use super::{
    Binding, Classes, Context, Model, Program, Uses, builtin_methods, builtins, call_free,
    captures, classes as resolve_classes, exceptions, imports, iteration, ordering, projection,
    recovery, types,
};
use crate::analysis::{
    aliases::InferredType, closure, iterables::Form, operators as analysis_operators,
};
use crate::hir::arena::NodeArena;
use crate::hir::decl as hir_decl;
use crate::hir::nodes::{
    AliasNode, AssertNode, AttrNode, CallNode, ComprehensionNode, DecoratorNode, ExceptHandlerNode,
    ExprNode, FunctionDefNode, ImportFromNode, LambdaNode, MatchClassNode, NameNode, OwnedNameNode,
    ParamWithDefaultNode, PatternNode, StmtNode, StmtSliceNode, TryNode, WithItemNode, WithNode,
};
use crate::hir::span::SpanExt;
use crate::library;
use crate::program;
use crate::rust_type;

/// Concrete `ty`/`ruff` implementation of [`ferropy_hir::frontend::Frontend`].
#[allow(dead_code)]
pub(crate) struct ResolveFrontend<'a, 'db> {
    program: &'a Program<'db>,
    classes: &'a Classes<'a, 'db>,
    arena: &'a NodeArena<'a>,
    models: Vec<Model<'db>>,
    dynamic: Vec<Uses<'db>>,
}

#[allow(dead_code)]
impl<'a, 'db> ResolveFrontend<'a, 'db> {
    pub(crate) fn new(
        program: &'a Program<'db>,
        classes: &'a Classes<'a, 'db>,
        arena: &'a NodeArena<'a>,
    ) -> Self {
        let models = (0..program.modules.len())
            .map(|module| super::module_model(program, module))
            .collect();
        let dynamic = (0..program.modules.len())
            .map(|module| super::dynamic_uses(program, classes, module))
            .collect();
        Self {
            program,
            classes,
            arena,
            models,
            dynamic,
        }
    }

    fn ctx(&self, ctx: QueryContext) -> Context<'_, 'db> {
        Context {
            program: self.program,
            module: ctx.module,
            model: &self.models[ctx.module],
            classes: self.classes,
            class: ctx.class,
            defining: ctx.defining,
        }
    }

    fn eval_order_source(
        &self,
        ctx: &Context<'_, 'db>,
        source: &OrderSource,
    ) -> ordering::OrderItems<'db> {
        match source {
            OrderSource::Exprs(handles) => {
                let nodes: Vec<_> = handles
                    .iter()
                    .map(|&h| ExprNode(self.arena.expr(h)))
                    .collect();
                ctx.order_items_from_nodes(&nodes)
            }
            OrderSource::ListExpr(h) => {
                ordering::OrderItems::from_list_expr(ctx, self.arena.expr(*h))
            }
            OrderSource::CallResult(h) => {
                ordering::OrderItems::from_call_result(ctx, self.arena.call(*h))
            }
            OrderSource::Iterable {
                call,
                iterable,
                name,
                keyed,
                kind,
            } => {
                let kind_ref = match kind {
                    IterKind::Range => iteration::IterKind::Range,
                    IterKind::View(v) => iteration::IterKind::View(v.as_str()),
                    IterKind::Items => iteration::IterKind::Items,
                    IterKind::Typed(ty, range) => iteration::IterKind::Typed(*ty, *range),
                };
                ordering::OrderItems::from_iterable(
                    ctx,
                    self.arena.call(*call),
                    self.arena.expr(*iterable),
                    name,
                    *keyed,
                    kind_ref,
                )
            }
            OrderSource::WithoutDictItems(inner) => {
                let items = self.eval_order_source(ctx, inner);
                items.without_dict_items(iteration::IterKind::Items)
            }
        }
    }
}

#[allow(dead_code)]
fn convert_source(source: program::Source) -> Source {
    match source {
        program::Source::Inert => Source::Inert,
        program::Source::FirstParty => Source::FirstParty,
        program::Source::Entry => Source::Entry,
        program::Source::Stub(s) => Source::Stub(s),
        program::Source::Skipped(s) => Source::Skipped(s),
        program::Source::Library(s) => Source::Library(s),
        program::Source::External(s) => Source::External(s),
        program::Source::Unresolved => Source::Unresolved,
    }
}

#[allow(dead_code)]
fn convert_function_read(read: program::FunctionRead) -> FunctionRead {
    match read {
        program::FunctionRead::Direct => FunctionRead::Direct,
        program::FunctionRead::Stored => FunctionRead::Stored,
        program::FunctionRead::Mixed => FunctionRead::Mixed,
    }
}

impl TypeQueries for ResolveFrontend<'_, '_> {
    fn ty(&self, ctx: QueryContext, node: TypedNode) -> Result<RustType> {
        let c = self.ctx(ctx);
        match node {
            TypedNode::Expr(h) => c.ty(&ExprNode(self.arena.expr(h))),
            TypedNode::Name(h) => c.ty(&NameNode(self.arena.name(h))),
            TypedNode::Attr(h) => c.ty(&AttrNode(self.arena.attr(h))),
            TypedNode::Call(h) => c.ty(&CallNode(self.arena.call(h))),
            TypedNode::Lambda(h) => c.ty(&LambdaNode(self.arena.lambda(h))),
            TypedNode::FunctionDef(h) => c.ty(&FunctionDefNode(self.arena.function_def(h))),
            TypedNode::ParamWithDefault(h) => {
                c.ty(&ParamWithDefaultNode(self.arena.param_with_default(h)))
            }
            TypedNode::Alias(h) => c.ty(&AliasNode(self.arena.alias(h))),
            TypedNode::ExceptHandler(h) => c.ty(&ExceptHandlerNode(self.arena.except_handler(h))),
        }
    }

    fn annotation_type(&self, ctx: QueryContext, annotation: ExprHandle) -> Result<RustType> {
        hir_decl::annotation_type(&self.ctx(ctx), self.arena.expr(annotation))
    }

    fn python_type(&self, ctx: QueryContext, node: TypedNode) -> String {
        let c = self.ctx(ctx);
        match node {
            TypedNode::Expr(h) => c.python_type_node(ExprNode(self.arena.expr(h))),
            TypedNode::Name(h) => c.python_type(self.arena.name(h)),
            TypedNode::Attr(h) => c.python_type(self.arena.attr(h)),
            TypedNode::Call(h) => c.python_type(self.arena.call(h)),
            TypedNode::Lambda(h) => c.python_type(self.arena.lambda(h)),
            TypedNode::FunctionDef(_)
            | TypedNode::ParamWithDefault(_)
            | TypedNode::Alias(_)
            | TypedNode::ExceptHandler(_) => unreachable!("python_type only queried on exprs"),
        }
    }

    fn is_never(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        self.ctx(ctx).is_never(ExprNode(self.arena.expr(expr)))
    }

    fn is_valued_type(&self, name: &str) -> bool {
        self.ctx(QueryContext {
            module: 0,
            class: None,
            defining: None,
        })
        .is_valued_type(name)
    }

    fn holds_only_objects(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        self.ctx(ctx)
            .holds_only_objects(ExprNode(self.arena.expr(expr)))
    }

    fn admitted(&self, ctx: QueryContext, node: TypedNode, exclude_none: bool) -> Option<Admitted> {
        let c = self.ctx(ctx);
        if !exclude_none && let TypedNode::Expr(h) = node {
            return types::admitted(&c, self.arena.expr(h));
        }
        match node {
            TypedNode::Expr(h) => types::admitted_excluding_none(&c, &ExprNode(self.arena.expr(h))),
            TypedNode::Name(h) => types::admitted_excluding_none(&c, &NameNode(self.arena.name(h))),
            TypedNode::Attr(h) => types::admitted_excluding_none(&c, &AttrNode(self.arena.attr(h))),
            TypedNode::Call(h) => types::admitted_excluding_none(&c, &CallNode(self.arena.call(h))),
            TypedNode::Lambda(h) => {
                types::admitted_excluding_none(&c, &LambdaNode(self.arena.lambda(h)))
            }
            TypedNode::FunctionDef(h) => {
                types::admitted_excluding_none(&c, &FunctionDefNode(self.arena.function_def(h)))
            }
            TypedNode::ParamWithDefault(h) => types::admitted_excluding_none(
                &c,
                &ParamWithDefaultNode(self.arena.param_with_default(h)),
            ),
            TypedNode::Alias(h) => {
                types::admitted_excluding_none(&c, &AliasNode(self.arena.alias(h)))
            }
            TypedNode::ExceptHandler(h) => {
                types::admitted_excluding_none(&c, &ExceptHandlerNode(self.arena.except_handler(h)))
            }
        }
    }

    fn has_dynamic_use(&self, ctx: QueryContext, range: Span) -> bool {
        self.dynamic[ctx.module].contains_key(&range.into_text_range())
    }

    fn dynamic_target(
        &self,
        ctx: QueryContext,
        range: Span,
    ) -> Result<Option<(RustType, Option<Admitted>)>> {
        types::dynamic_target(&self.ctx(ctx), &self.dynamic[ctx.module], range)
    }

    fn held_attribute_type(
        &self,
        ctx: QueryContext,
        concrete: usize,
        name: &str,
    ) -> Result<(RustType, Option<Admitted>)> {
        types::held_attribute_type(&self.ctx(ctx), concrete, name)
    }

    fn fold_kinds(&self, ctx: QueryContext, call: CallHandle) -> Option<Vec<RustType>> {
        types::fold_kinds(&self.ctx(ctx), self.arena.call(call))
    }

    fn returns_none(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool {
        types::returns_none(&self.ctx(ctx), self.arena.function_def(def))
    }

    fn member_objects(&self, ctx: QueryContext, expr: ExprHandle) -> Option<Receivers> {
        types::member_objects(&self.ctx(ctx), self.arena.expr(expr))
    }

    fn is_function_literal(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        types::is_function_literal(&self.ctx(ctx), self.arena.expr(expr))
    }

    fn specializes(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        self.ctx(ctx).specializes(ExprNode(self.arena.expr(expr)))
    }

    fn builtin_method_args(&self, ctx: QueryContext, attr: AttrHandle) -> Option<Taken> {
        builtin_methods::argument_types(&self.ctx(ctx), self.arena.attr(attr))
    }

    fn exact_class(&self, ctx: QueryContext, expr: ExprHandle) -> Option<usize> {
        let model = &self.models[ctx.module];
        let ty = self.arena.expr(expr).inferred_type(model)?;
        let (class, true) = self.classes.exact(model, ty, ctx.class)? else {
            return None;
        };
        Some(class)
    }

    fn held_class(&self, ctx: QueryContext, expr: ExprHandle) -> Option<Vec<usize>> {
        let model = &self.models[ctx.module];
        let ty = self.arena.expr(expr).inferred_type(model)?;
        self.classes
            .held(&self.program.classes, model, ty, ctx.class)
    }

    fn enumeration_of(&self, ctx: QueryContext, expr: ExprHandle) -> Option<usize> {
        let c = self.ctx(ctx);
        let en = c.enumeration(self.arena.expr(expr))?;
        self.classes
            .entries
            .iter()
            .position(|entry| entry.enumeration.as_ref().is_some_and(|e| ptr::eq(e, en)))
    }
}

impl SymbolQueries for ResolveFrontend<'_, '_> {
    fn is_python_builtin(&self, name: &str, minor: u8) -> bool {
        super::is_python_builtin(name, minor)
    }

    fn named_builtin(&self, ctx: QueryContext, expr: ExprHandle) -> Option<Builtin> {
        self.ctx(ctx).named_builtin(ExprNode(self.arena.expr(expr)))
    }

    fn is_builtin(&self, ctx: QueryContext, expr: ExprHandle, name: &str) -> bool {
        self.ctx(ctx)
            .is_builtin(ExprNode(self.arena.expr(expr)), name)
    }

    fn builtin_class(&self, ctx: QueryContext, expr: ExprHandle) -> Option<&'static str> {
        self.ctx(ctx).builtin_class(ExprNode(self.arena.expr(expr)))
    }

    fn builtin_class_info(
        &self,
        ctx: QueryContext,
        expr: ExprHandle,
    ) -> Option<(BuiltinClass, bool, bool)> {
        self.ctx(ctx)
            .builtin_class_info(ExprNode(self.arena.expr(expr)))
    }

    fn aliased_builtin_class_info(
        &self,
        ctx: QueryContext,
        expr: ExprHandle,
    ) -> Option<(BuiltinClass, bool, bool)> {
        self.ctx(ctx)
            .aliased_builtin_class_info(ExprNode(self.arena.expr(expr)))
    }

    fn is_aliased_builtin(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        self.ctx(ctx)
            .is_aliased_builtin(ExprNode(self.arena.expr(expr)))
    }

    fn builtin_class_method(
        &self,
        ctx: QueryContext,
        callee: ExprHandle,
        class_name: &str,
    ) -> bool {
        let model = &self.models[ctx.module];
        let expr = self.arena.expr(callee);
        match class_name {
            "bytes" => builtins::bytes_class_method(model, expr),
            "str" => builtins::str_class_method(model, expr),
            "dict" => builtins::dict_class_method(model, expr),
            _ => false,
        }
    }

    fn is_super(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        self.ctx(ctx).is_super(ExprNode(self.arena.expr(expr)))
    }

    fn is_str_class_method(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        self.ctx(ctx)
            .is_str_class_method(ExprNode(self.arena.expr(expr)))
    }

    fn is_param_spec_attribute(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        self.ctx(ctx)
            .is_param_spec_attribute(ExprNode(self.arena.expr(expr)))
    }

    fn is_object_setattr(&self, ctx: QueryContext, func: ExprHandle) -> bool {
        self.ctx(ctx)
            .is_object_setattr(ExprNode(self.arena.expr(func)))
    }

    fn binding(&self, module: usize, name: &str) -> HirBinding {
        match self.program.binding(module, name) {
            Binding::Function(m, def) => {
                if let Some(h) = self.arena.find_function_def(def) {
                    HirBinding::Function(m, h)
                } else {
                    HirBinding::Other
                }
            }
            Binding::Class(m, class) => {
                if let Some(h) = self.arena.find_class_def(class) {
                    HirBinding::Class(m, h)
                } else {
                    HirBinding::Other
                }
            }
            Binding::Block(m) => HirBinding::Block(m),
            Binding::Library(f) => HirBinding::Library(f),
            Binding::Module => HirBinding::Module,
            Binding::External => HirBinding::External,
            Binding::Other => HirBinding::Other,
        }
    }

    fn names_alias(&self, module: usize, name: &str) -> bool {
        self.program.names_alias(module, name)
    }

    fn binding_callable_name(&self, module: usize, name: &str) -> Option<(usize, String)> {
        self.ctx(QueryContext {
            module,
            class: None,
            defining: None,
        })
        .binding_callable_name(module, name)
        .map(|(m, s)| (m, s.to_owned()))
    }

    fn library_function(&self, ctx: QueryContext, func: ExprHandle) -> Option<&'static Function> {
        self.ctx(ctx)
            .library_function(ExprNode(self.arena.expr(func)))
    }

    fn library_module_of(&self, ctx: QueryContext, expr: ExprHandle) -> Option<String> {
        library::module_of(&self.models[ctx.module], self.arena.expr(expr))
    }

    fn is_builtin_method(&self, ctx: QueryContext, receiver: RustType, attr: AttrHandle) -> bool {
        rust_type::builtin_method(&self.models[ctx.module], receiver, self.arena.attr(attr))
    }

    fn async_operation(
        &self,
        ctx: QueryContext,
        call: CallHandle,
    ) -> Option<(AsyncKind, ExprHandle, Vec<ExprHandle>)> {
        let (kind, target, args) = self
            .ctx(ctx)
            .async_operation(CallNode(self.arena.call(call)))?;
        let target_h = self.arena.find_expr(target.0)?;
        let arg_hs = args
            .into_iter()
            .map(|a| self.arena.find_expr(a.0))
            .collect::<Option<Vec<_>>>()?;
        Some((kind, target_h, arg_hs))
    }

    fn names_function(&self, ctx: QueryContext, name: NameHandle) -> bool {
        self.ctx(ctx)
            .names_function(NameNode(self.arena.name(name)))
    }

    fn function_read(&self, ctx: QueryContext, expr: ExprHandle) -> FunctionRead {
        convert_function_read(self.ctx(ctx).function_read(ExprNode(self.arena.expr(expr))))
    }

    fn reads_overload(&self, ctx: QueryContext, name: NameHandle) -> bool {
        self.ctx(ctx)
            .reads_overload(NameNode(self.arena.name(name)))
    }

    fn is_overload_def(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool {
        self.ctx(ctx)
            .is_overload_def(FunctionDefNode(self.arena.function_def(def)))
    }

    fn is_decorated_def(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool {
        self.ctx(ctx)
            .is_decorated_def(FunctionDefNode(self.arena.function_def(def)))
    }

    fn running_decorators(
        &self,
        ctx: QueryContext,
        def: FunctionDefHandle,
    ) -> Vec<DecoratorHandle> {
        self.ctx(ctx)
            .running_decorators(FunctionDefNode(self.arena.function_def(def)))
            .into_iter()
            .filter_map(|d| self.arena.find_decorator(d.0))
            .collect()
    }

    fn is_marker_decorator(&self, ctx: QueryContext, decorator: DecoratorHandle) -> bool {
        self.ctx(ctx)
            .is_marker_decorator(DecoratorNode(self.arena.decorator(decorator)))
    }

    fn reads_alias_name(&self, ctx: QueryContext, name: NameHandle) -> bool {
        self.ctx(ctx)
            .reads_alias_name(NameNode(self.arena.name(name)))
    }

    fn is_implicit(&self, ctx: QueryContext, name: NameHandle) -> bool {
        self.ctx(ctx).is_implicit(NameNode(self.arena.name(name)))
    }

    fn is_implicit_name(&self, ctx: QueryContext, name: NameHandle) -> bool {
        self.ctx(ctx)
            .is_implicit_name(NameNode(self.arena.name(name)))
    }

    fn is_final(&self, ctx: QueryContext, name: NameHandle) -> bool {
        self.ctx(ctx).is_final(NameNode(self.arena.name(name)))
    }

    fn is_overloaded(&self, module: usize, name: &str) -> bool {
        self.ctx(QueryContext {
            module,
            class: None,
            defining: None,
        })
        .is_overloaded(module, name)
    }

    fn is_overloaded_method(&self, module: usize, owner: usize, name: &str) -> bool {
        self.ctx(QueryContext {
            module,
            class: None,
            defining: None,
        })
        .is_overloaded_method(module, owner, name)
    }

    fn is_descriptor_def(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool {
        self.ctx(ctx)
            .is_descriptor_def(FunctionDefNode(self.arena.function_def(def)))
    }

    fn module_of(&self, ctx: QueryContext, expr: ExprHandle) -> Option<usize> {
        self.ctx(ctx).module_of(ExprNode(self.arena.expr(expr)))
    }

    fn package_binds_name(&self, package: usize, name: &str) -> bool {
        self.ctx(QueryContext {
            module: package,
            class: None,
            defining: None,
        })
        .package_binds_name(package, name)
    }

    fn early_bindings(
        &self,
        module: usize,
        hir_module: &HirModule,
    ) -> (HashSet<String>, HashMap<String, Vec<String>>) {
        imports::early_bindings(self.program, self.arena, module, hir_module)
    }

    fn import_top_level(&self, ctx: QueryContext, alias: AliasHandle) -> Vec<usize> {
        self.ctx(ctx)
            .import_top_level(AliasNode(self.arena.alias(alias)))
    }

    fn import_alias(&self, ctx: QueryContext, alias: AliasHandle) -> Vec<usize> {
        self.ctx(ctx)
            .import_alias(AliasNode(self.arena.alias(alias)))
    }

    fn import_from(&self, ctx: QueryContext, import: ImportFromHandle) -> Vec<usize> {
        self.ctx(ctx)
            .import_from(ImportFromNode(self.arena.import_from(import)))
    }

    fn import_from_alias(
        &self,
        ctx: QueryContext,
        import: ImportFromHandle,
        alias: AliasHandle,
    ) -> Vec<usize> {
        self.ctx(ctx).import_from_alias(
            ImportFromNode(self.arena.import_from(import)),
            AliasNode(self.arena.alias(alias)),
        )
    }

    fn import_source(&self, module: usize, name: Option<&str>, level: u32) -> Source {
        convert_source(self.program.source(module, name, level))
    }

    fn source_index(&self, ctx: QueryContext, import: ImportFromHandle) -> Option<usize> {
        self.ctx(ctx)
            .source_index(ImportFromNode(self.arena.import_from(import)))
    }

    fn imports_type_checking(
        &self,
        ctx: QueryContext,
        import: ImportFromHandle,
        alias: AliasHandle,
    ) -> bool {
        self.ctx(ctx).imports_type_checking(
            ImportFromNode(self.arena.import_from(import)),
            AliasNode(self.arena.alias(alias)),
        )
    }

    fn plan_import_from_alias(
        &self,
        ctx: QueryContext,
        import: ImportFromHandle,
        source: Option<usize>,
        alias: AliasHandle,
        stores_value: bool,
        block_function: bool,
    ) -> Result<ImportFromAliasPlan, ImportRejection> {
        imports::plan_import_from_alias(
            &self.ctx(ctx),
            self.arena.import_from(import),
            source,
            self.arena.alias(alias),
            stores_value,
            block_function,
        )
    }

    fn check_reexport(
        &self,
        ctx: QueryContext,
        module: usize,
        name: &str,
        range: Span,
    ) -> Result<(), ImportRejection> {
        imports::check_reexport(&self.ctx(ctx), module, name, range)
    }

    fn reads_member(&self, ctx: QueryContext, name: NameHandle) -> bool {
        imports::reads_member(&self.ctx(ctx), self.arena.name(name))
    }

    fn is_type_parameter(&self, ctx: QueryContext, name: NameHandle) -> bool {
        imports::is_type_parameter(&self.ctx(ctx), self.arena.name(name))
    }

    fn submodule_imported_on_all_paths(
        &self,
        ctx: QueryContext,
        base: NameHandle,
        dotted: &str,
    ) -> bool {
        imports::submodule_imported_on_all_paths(&self.ctx(ctx), self.arena.name(base), dotted)
    }

    fn resolve_imported_function(
        &self,
        ctx: QueryContext,
        call_range: Span,
        name: NameHandle,
        verb: &str,
    ) -> Result<Option<(usize, String)>, ImportRejection> {
        imports::resolve_imported_function(&self.ctx(ctx), call_range, self.arena.name(name), verb)
    }
}

impl ScopeQueries for ResolveFrontend<'_, '_> {
    fn location(&self, ctx: QueryContext, offset: Offset) -> String {
        self.ctx(ctx).location(offset)
    }

    fn annotations_evaluated(&self, ctx: QueryContext, python: HirPythonVersion) -> bool {
        self.ctx(ctx).annotations_evaluated(python)
    }

    fn is_module_level(&self, ctx: QueryContext, name: NameHandle) -> bool {
        self.ctx(ctx)
            .is_module_level(NameNode(self.arena.name(name)))
    }

    fn function_free_names(&self, ctx: QueryContext, def: FunctionDefHandle) -> Vec<String> {
        self.ctx(ctx)
            .function_free_names(FunctionDefNode(self.arena.function_def(def)))
    }

    fn function_defers(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool {
        self.ctx(ctx)
            .function_defers(FunctionDefNode(self.arena.function_def(def)))
    }

    fn function_role(&self, ctx: QueryContext, defining: usize, def: FunctionDefHandle) -> Role {
        self.ctx(ctx)
            .function_role(defining, FunctionDefNode(self.arena.function_def(def)))
    }

    fn function_has_descriptor(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool {
        self.ctx(ctx)
            .function_has_descriptor(FunctionDefNode(self.arena.function_def(def)))
    }

    fn function_returns_none(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool {
        self.ctx(ctx)
            .function_returns_none(FunctionDefNode(self.arena.function_def(def)))
    }

    fn function_yields(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool {
        self.ctx(ctx)
            .function_yields(FunctionDefNode(self.arena.function_def(def)))
    }

    fn function_returns_value(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool {
        self.ctx(ctx)
            .function_returns_value(FunctionDefNode(self.arena.function_def(def)))
    }

    fn function_always_returns(&self, ctx: QueryContext, def: FunctionDefHandle) -> bool {
        self.ctx(ctx)
            .function_always_returns(FunctionDefNode(self.arena.function_def(def)))
    }

    fn function_declared_globals(
        &self,
        ctx: QueryContext,
        def: FunctionDefHandle,
    ) -> HashSet<String> {
        self.ctx(ctx)
            .function_declared_globals(FunctionDefNode(self.arena.function_def(def)))
    }

    fn function_stores_name(&self, ctx: QueryContext, def: FunctionDefHandle, name: &str) -> bool {
        self.ctx(ctx)
            .function_stores_name(FunctionDefNode(self.arena.function_def(def)), name)
    }

    fn lambda_unfixed(&self, ctx: QueryContext, lambda: LambdaHandle) -> Option<NameHandle> {
        let name = self
            .ctx(ctx)
            .lambda_unfixed(LambdaNode(self.arena.lambda(lambda)))?;
        self.arena.find_name(name.0)
    }

    fn lambda_walrus_targets(&self, ctx: QueryContext, lambda: LambdaHandle) -> Vec<String> {
        self.ctx(ctx)
            .lambda_walrus_targets(LambdaNode(self.arena.lambda(lambda)))
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn generator_shared_reads(
        &self,
        ctx: QueryContext,
        generator: GeneratorHandle,
    ) -> Vec<NameHandle> {
        let parsed = &self.program.modules[ctx.module].parsed;
        let model = &self.models[ctx.module];
        closure::shared(model, parsed, self.arena.generator(generator))
            .into_iter()
            .filter_map(|shared| self.arena.find_name(shared.reads[0]))
            .collect()
    }

    fn awaits_in(
        &self,
        ctx: QueryContext,
        generators: &[ComprehensionHandle],
        elements: &[ExprHandle],
    ) -> bool {
        let gens: Vec<_> = generators
            .iter()
            .map(|&h| ComprehensionNode(self.arena.comprehension(h)))
            .collect();
        let elts: Vec<_> = elements
            .iter()
            .map(|&h| ExprNode(self.arena.expr(h)))
            .collect();
        self.ctx(ctx).awaits_in(&gens, &elts)
    }

    fn is_steady_binding(
        &self,
        ctx: QueryContext,
        bindings: &[NameHandle],
        name: NameHandle,
    ) -> bool {
        let owned: Vec<_> = bindings
            .iter()
            .map(|&h| OwnedNameNode(self.arena.name(h).clone()))
            .collect();
        self.ctx(ctx)
            .is_steady_binding(&owned, NameNode(self.arena.name(name)))
    }

    fn free_captures(
        &self,
        ctx: QueryContext,
        chain: &[&HirFunction],
        nested: &HirFunction,
    ) -> Result<Vec<ResolvedCapture>> {
        captures::free_captures(&self.ctx(ctx), self.arena, chain, nested)
    }

    fn fallback_direct_capture(
        &self,
        ctx: QueryContext,
        chain: &[&HirFunction],
        nested: &HirFunction,
        binder_key: &str,
        name: &str,
    ) -> Result<ResolvedCapture> {
        captures::fallback_direct_capture(
            &self.ctx(ctx),
            self.arena,
            chain,
            nested,
            binder_key,
            name,
        )
    }

    fn inert(&self, module: usize, stmt: StmtHandle) -> bool {
        call_free::inert(self.program, module, self.arena.stmt(stmt))
    }

    fn call_free(&self, module: usize, stmt: StmtHandle, checked: bool, reads: Reads) -> bool {
        call_free::call_free(
            self.program,
            self.classes,
            module,
            self.arena.stmt(stmt),
            checked,
            reads,
        )
    }

    fn assert_passes(&self, ctx: QueryContext, assert: AssertHandle) -> bool {
        self.ctx(ctx)
            .assert_passes(AssertNode(self.arena.assert(assert)))
    }

    fn expr_is_false(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        self.ctx(ctx).expr_is_false(ExprNode(self.arena.expr(expr)))
    }

    fn clauses_diverge(&self, ctx: QueryContext, clauses: TryHandle) -> bool {
        self.ctx(ctx)
            .clauses_diverge(TryNode(self.arena.r#try(clauses)))
    }

    fn stmt_slice_runs(&self, ctx: QueryContext, stmts: StmtSliceHandle) -> bool {
        self.ctx(ctx)
            .stmt_slice_runs(StmtSliceNode(self.arena.stmt_slice(stmts)))
    }

    fn stmt_slice_deletions(&self, ctx: QueryContext, stmts: StmtSliceHandle) -> HashSet<String> {
        self.ctx(ctx)
            .stmt_slice_deletions(StmtSliceNode(self.arena.stmt_slice(stmts)))
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn try_pre_finally_deletions(&self, ctx: QueryContext, clauses: TryHandle) -> Vec<String> {
        self.ctx(ctx)
            .try_pre_finally_deletions(TryNode(self.arena.r#try(clauses)))
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn with_diverges_within(
        &self,
        ctx: QueryContext,
        statement: WithHandle,
        rest: &[WithItemHandle],
    ) -> bool {
        let items: Vec<_> = rest
            .iter()
            .map(|&h| WithItemNode(self.arena.with_item(h)))
            .collect();
        self.ctx(ctx)
            .with_diverges_within(WithNode(self.arena.with(statement)), &items)
    }

    fn manager_suppresses(&self, ctx: QueryContext, expr: ExprHandle, is_async: bool) -> bool {
        self.ctx(ctx)
            .manager_suppresses(ExprNode(self.arena.expr(expr)), is_async)
    }

    fn loop_deletions(
        &self,
        ctx: QueryContext,
        body: StmtSliceHandle,
    ) -> (HashSet<String>, HashSet<String>) {
        let (a, b) = self
            .ctx(ctx)
            .loop_deletions(StmtSliceNode(self.arena.stmt_slice(body)));
        (
            a.into_iter().map(str::to_owned).collect(),
            b.into_iter().map(str::to_owned).collect(),
        )
    }

    fn named_bound(
        &self,
        ctx: QueryContext,
        expr: ExprHandle,
        outcome: Option<bool>,
    ) -> HashSet<String> {
        self.ctx(ctx)
            .named_bound(ExprNode(self.arena.expr(expr)), outcome)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn stored_names(&self, ctx: QueryContext, stmt: StmtHandle) -> Vec<String> {
        self.ctx(ctx)
            .stored_names(StmtNode(self.arena.stmt(stmt)))
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn stmt_is_gated(&self, ctx: QueryContext, stmt: StmtHandle, gated: &[Span]) -> bool {
        self.ctx(ctx)
            .stmt_is_gated(StmtNode(self.arena.stmt(stmt)), gated)
    }

    fn header_target_names(&self, ctx: QueryContext, stmt: StmtHandle) -> Vec<String> {
        self.ctx(ctx)
            .header_target_names(StmtNode(self.arena.stmt(stmt)))
    }

    fn is_unreachable(&self, ctx: QueryContext, range: Span) -> bool {
        self.ctx(ctx).is_unreachable(range)
    }

    fn named_exceptions(&self, ctx: QueryContext, classes: ExprHandle) -> Vec<ExprHandle> {
        self.ctx(ctx)
            .named_exceptions(ExprNode(self.arena.expr(classes)))
            .into_iter()
            .filter_map(|e| self.arena.find_expr(e.0))
            .collect()
    }

    fn raised_anew(&self, ctx: QueryContext, expr: ExprHandle, ty: RustType) -> bool {
        exceptions::raised_anew(&self.ctx(ctx), self.arena.expr(expr), ty)
    }

    fn builtin_exception_kind(
        &self,
        ctx: QueryContext,
        expr: ExprHandle,
    ) -> Option<(&'static str, bool)> {
        exceptions::builtin_exception_kind(&self.ctx(ctx), self.arena.expr(expr))
    }

    fn resolve_builtin_exception_alias(
        &self,
        ctx: QueryContext,
        name: ExprHandle,
    ) -> Option<(&'static str, bool)> {
        exceptions::resolve_builtin_exception_alias(&self.ctx(ctx), self.arena.expr(name))
    }

    fn probe_bindings(&self, ctx: QueryContext, expr: ExprHandle) -> Vec<(String, RustType)> {
        recovery::probe_bindings(&self.ctx(ctx), self.arena.expr(expr))
    }

    fn enclosing_unit(&self, ctx: QueryContext, range: Span) -> Option<Span> {
        recovery::enclosing_unit(&self.ctx(ctx), range)
    }

    fn has_partial_types(
        &self,
        ctx: QueryContext,
        gated: &[Vec<Span>],
        undeclared: &[(usize, Span)],
        stmt: StmtHandle,
    ) -> bool {
        recovery::has_partial_types(&self.ctx(ctx), gated, undeclared, self.arena.stmt(stmt))
    }

    fn probe_candidates(
        &self,
        ctx: QueryContext,
        gated: &[Span],
        stmt: StmtHandle,
    ) -> Vec<HirProbeCandidate> {
        recovery::probe_candidates(&self.ctx(ctx), gated, self.arena.stmt(stmt))
            .into_iter()
            .filter_map(|candidate| {
                Some(HirProbeCandidate {
                    expr: self.arena.find_expr(candidate.expr)?,
                    condition: candidate.condition,
                    poisoned: candidate.poisoned,
                })
            })
            .collect()
    }
}

impl ClassAndPatternQueries for ResolveFrontend<'_, '_> {
    fn class_of(&self, ctx: QueryContext, expr: ExprHandle) -> Result<Option<(usize, bool)>> {
        resolve_classes::class_of(&self.ctx(ctx), ExprNode(self.arena.expr(expr)))
    }

    fn is_subclass_of(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        resolve_classes::is_subclass_of(&self.ctx(ctx), ExprNode(self.arena.expr(expr)))
    }

    fn may_hold_enum(
        &self,
        ctx: QueryContext,
        constructed: &HashSet<usize>,
        function: ExprHandle,
    ) -> bool {
        resolve_classes::may_hold_enum(&self.ctx(ctx), constructed, self.arena.expr(function))
    }

    fn accepts_name(
        &self,
        ctx: QueryContext,
        definer: usize,
        def: FunctionDefHandle,
        owner: usize,
    ) -> bool {
        resolve_classes::accepts_name(&self.ctx(ctx), definer, self.arena.function_def(def), owner)
    }

    fn method_role_of(
        &self,
        ctx: QueryContext,
        class: usize,
        def: FunctionDefHandle,
    ) -> (String, Role) {
        self.ctx(ctx)
            .method_role_of(class, FunctionDefNode(self.arena.function_def(def)))
    }

    fn names_class_statically(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        self.ctx(ctx)
            .names_class_statically(ExprNode(self.arena.expr(expr)))
    }

    fn names_class_parameter(&self, ctx: QueryContext, name: NameHandle, range: Span) -> bool {
        self.ctx(ctx)
            .names_class_parameter(NameNode(self.arena.name(name)), range)
    }

    fn can_read_class_parameter(
        &self,
        ctx: QueryContext,
        name: NameHandle,
        param_name: &str,
        range: Span,
    ) -> bool {
        self.ctx(ctx)
            .can_read_class_parameter(NameNode(self.arena.name(name)), param_name, range)
    }

    fn is_generic_base(&self, ctx: QueryContext, expr: ExprHandle) -> bool {
        self.ctx(ctx)
            .is_generic_base(ExprNode(self.arena.expr(expr)))
    }

    fn class_attribute_rust_type(
        &self,
        ctx: QueryContext,
        class: usize,
        name: &str,
    ) -> Option<Result<RustType>> {
        let c = self.ctx(ctx);
        let ty = c.class_attribute_type(class, name)?;
        Some(c.rust_type(ty).map_err(|e| anyhow::anyhow!("{e:?}")))
    }

    fn is_plain_class_attribute(&self, ctx: QueryContext, class: usize, name: &str) -> bool {
        self.ctx(ctx).is_plain_class_attribute(class, name)
    }

    fn dataclass_container(&self, ctx: QueryContext, expr: ExprHandle) -> Option<&'static str> {
        self.ctx(ctx)
            .dataclass_container(ExprNode(self.arena.expr(expr)))
    }

    fn operator_attempts(
        &self,
        op: OperatorOperation,
        left: Option<usize>,
        right: Option<usize>,
    ) -> Vec<OperatorAttempt> {
        let op = match op {
            OperatorOperation::Binary(o) => analysis_operators::Operation::Binary(o),
            OperatorOperation::Augmented(o) => analysis_operators::Operation::Augmented(o),
            OperatorOperation::Ordering(o) => analysis_operators::Operation::Ordering(o),
        };
        op.attempts(self.program, self.classes, left, right)
            .into_iter()
            .map(|a| OperatorAttempt {
                side: a.side,
                dunder: a.dunder,
                owner: a.owner,
                def: a.def.and_then(|d| self.arena.find_function_def(d)),
                concrete: a.concrete,
                other: a.other,
                defers: a.defers,
            })
            .collect()
    }

    fn unary_operator_attempt(&self, dunder: Dunder, concrete: usize) -> Option<OperatorAttempt> {
        analysis_operators::unary_attempt(self.program, self.classes, dunder, concrete).map(|a| {
            OperatorAttempt {
                side: a.side,
                dunder: a.dunder,
                owner: a.owner,
                def: a.def.and_then(|d| self.arena.find_function_def(d)),
                concrete: a.concrete,
                other: a.other,
                defers: a.defers,
            }
        })
    }

    fn pattern_capture_type(&self, ctx: QueryContext, name: &str, range: Span) -> RustType {
        self.ctx(ctx).pattern_capture_type(name, range)
    }

    fn pattern_captures(&self, ctx: QueryContext, pattern: PatternHandle) -> Vec<(String, Span)> {
        self.ctx(ctx)
            .pattern_captures(PatternNode(self.arena.pattern(pattern)))
            .into_iter()
            .map(|(n, r)| (n.to_owned(), r))
            .collect()
    }

    fn class_pattern_is_builtin(&self, ctx: QueryContext, cls: ExprHandle) -> bool {
        self.ctx(ctx)
            .class_pattern_is_builtin(ExprNode(self.arena.expr(cls)))
    }

    fn class_pattern_attributes(
        &self,
        ctx: QueryContext,
        class: usize,
        pattern: MatchClassHandle,
    ) -> Result<Vec<(String, PatternHandle)>> {
        let pairs = self
            .ctx(ctx)
            .class_pattern_attributes(class, MatchClassNode(self.arena.match_class(pattern)))?;
        Ok(pairs
            .into_iter()
            .filter_map(|(name, p)| Some((name, self.arena.find_pattern(p.0)?)))
            .collect())
    }

    fn class_pattern_keywords(
        &self,
        ctx: QueryContext,
        pattern: MatchClassHandle,
    ) -> Vec<(String, PatternHandle)> {
        self.ctx(ctx)
            .class_pattern_keywords(MatchClassNode(self.arena.match_class(pattern)))
            .into_iter()
            .filter_map(|(name, p)| Some((name, self.arena.find_pattern(p.0)?)))
            .collect()
    }
}

impl CollectionQueries for ResolveFrontend<'_, '_> {
    fn iter_form(&self, ctx: QueryContext, iterable: ExprHandle) -> IterForm {
        match iteration::form(&self.ctx(ctx), self.arena.expr(iterable)) {
            Form::Range(call) => self
                .arena
                .find_call(call)
                .map_or(IterForm::Value, IterForm::Range),
            Form::View(expr, method) => self
                .arena
                .find_expr(expr)
                .map_or(IterForm::Value, |h| IterForm::View(h, method.to_owned())),
            Form::Members(expr) => self
                .arena
                .find_expr(expr)
                .map_or(IterForm::Value, IterForm::Members),
            Form::Generator(gen_expr) => self
                .arena
                .find_generator(gen_expr)
                .map_or(IterForm::Value, IterForm::Generator),
            Form::Value => IterForm::Value,
        }
    }

    fn iter_item_type(&self, ctx: QueryContext, iterable: ExprHandle) -> RustType {
        iteration::item_type(&self.ctx(ctx), self.arena.expr(iterable))
    }

    fn proj_check_attribute(
        &self,
        ctx: QueryContext,
        attr: AttrHandle,
    ) -> Result<(), ProjectionError> {
        projection::check_attribute(&self.ctx(ctx), self.arena.attr(attr))
    }

    fn proj_check_origin(
        &self,
        ctx: QueryContext,
        expr: ExprHandle,
    ) -> Result<(), ProjectionError> {
        projection::check_origin(&self.ctx(ctx), self.arena.expr(expr))
    }

    fn proj_check_item(
        &self,
        ctx: QueryContext,
        item: SubscriptHandle,
    ) -> Result<(), ProjectionError> {
        projection::check_item(&self.ctx(ctx), self.arena.subscript(item))
    }

    fn proj_mutable_item_type(
        &self,
        ctx: QueryContext,
        receiver: ExprHandle,
        container: RustType,
    ) -> Result<RustType, ProjectionError> {
        projection::mutable_item_type(&self.ctx(ctx), self.arena.expr(receiver), container)
    }

    fn proj_union_item_type(
        &self,
        ctx: QueryContext,
        container: ExprHandle,
        item: Option<(SubscriptHandle, bool)>,
        inferred: RustType,
    ) -> Result<RustType, ProjectionError> {
        let item = item.map(|(h, b)| (self.arena.subscript(h), b));
        projection::union_item_type(&self.ctx(ctx), self.arena.expr(container), item, inferred)
    }

    fn proj_dict_key_type(
        &self,
        ctx: QueryContext,
        receiver: ExprHandle,
    ) -> Result<RustType, ProjectionError> {
        projection::dict_key_type(&self.ctx(ctx), self.arena.expr(receiver))
    }

    fn proj_type_argument(
        &self,
        ctx: QueryContext,
        receiver: ExprHandle,
        container: ContainerKind,
        position: usize,
    ) -> Result<RustType, ProjectionError> {
        projection::type_argument(
            &self.ctx(ctx),
            self.arena.expr(receiver),
            container,
            position,
        )
    }

    fn order_joined_rust_type(&self, ctx: QueryContext, source: &OrderSource) -> RustType {
        let c = self.ctx(ctx);
        self.eval_order_source(&c, source).joined_rust_type(&c)
    }

    fn order_check_ordered(
        &self,
        ctx: QueryContext,
        source: &OrderSource,
        call: CallHandle,
        name: &str,
        iterable: ExprHandle,
    ) -> Result<(), OrderRejection> {
        let c = self.ctx(ctx);
        self.eval_order_source(&c, source).check_ordered(
            &c,
            self.arena.call(call),
            name,
            self.arena.expr(iterable),
        )
    }

    fn order_orders_builtin_keys(
        &self,
        ctx: QueryContext,
        source: &OrderSource,
        key: ExprHandle,
        returns: RustType,
    ) -> bool {
        let c = self.ctx(ctx);
        self.eval_order_source(&c, source)
            .orders_builtin_keys(&c, self.arena.expr(key), returns)
    }

    fn order_check_value(
        &self,
        ctx: QueryContext,
        source: &OrderSource,
        function: ExprHandle,
        name: &str,
        single: bool,
    ) -> Result<(), OrderRejection> {
        let c = self.ctx(ctx);
        self.eval_order_source(&c, source).check_ordering_value(
            &c,
            self.arena.expr(function),
            name,
            single,
        )
    }

    fn order_check_pair(
        &self,
        ctx: QueryContext,
        op: HirCmpOp,
        left: ExprHandle,
        right: ExprHandle,
    ) -> Result<(), OrderRejection> {
        ordering::check_ordered_pair(
            &self.ctx(ctx),
            op,
            self.arena.expr(left),
            self.arena.expr(right),
        )
    }

    fn order_check_field(
        &self,
        ctx: QueryContext,
        op: HirCmpOp,
        annotation: ExprHandle,
    ) -> Result<(), OrderRejection> {
        ordering::check_ordered_field(&self.ctx(ctx), op, self.arena.expr(annotation))
    }

    fn order_check_key_return(
        &self,
        ctx: QueryContext,
        call: CallHandle,
        key: ExprHandle,
        name: &str,
    ) -> Result<(), OrderRejection> {
        ordering::check_key_return(
            &self.ctx(ctx),
            self.arena.call(call),
            self.arena.expr(key),
            name,
        )
    }

    fn ordering_function(&self, ctx: QueryContext, function: ExprHandle) -> Option<&'static str> {
        ordering::ordering_function(&self.ctx(ctx), self.arena.expr(function))
    }
}
