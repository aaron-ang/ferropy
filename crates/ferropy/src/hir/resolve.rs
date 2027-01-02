//! Semantic queries isolated from `codegen/`, returning plain data and plan
//! types so emitters do not depend directly on `ty_*` internals.

pub(crate) mod builtin_methods;
pub(crate) mod builtins;
pub(crate) mod c_abi;
pub(crate) mod call_free;
pub(crate) mod captures;
pub(crate) mod classes;
pub(crate) mod exceptions;
pub(crate) mod frontend;
pub(crate) mod imports;
pub(crate) mod iteration;
pub(crate) mod ordering;
pub(crate) mod projection;
pub(crate) mod recovery;
pub(crate) mod shared_methods;
pub(crate) mod types;

use std::collections::HashSet;

use anyhow::{Context as _, Result, anyhow};
use ruff_db::{
    files::File as RuffFile,
    source,
    system::{SystemPath as RuffSystemPath, SystemPathBuf as RuffSystemPathBuf},
};
use ruff_python_ast::{
    Expr, ExprName, ExprRef, Stmt,
    visitor::{self, Visitor},
};
use ruff_python_stdlib::{builtins as stdlib_builtins, identifiers};
use ruff_text_size::TextRange;
use ty_python_semantic::types::Type;

use super::builtins::Builtin;
use super::nodes::{
    AliasNode, AssertNode, CallNode, ClassDefNode, ComprehensionNode, DecoratorNode, ExprNode,
    FunctionDefNode, GeneratorNode, ImportFromNode, LambdaNode, MatchClassNode, NameNode,
    OwnedNameNode, PatternNode, StmtNode, StmtSliceNode, TryNode, WithItemNode, WithNode,
};
use super::ops::{self, HirPythonVersion};
use super::span::{Offset, OffsetExt, Span, SpanExt, Spanned};

pub(crate) use crate::analysis::aliases::InferredType;
pub(crate) use crate::analysis::asynchronous::Kind as AsyncKind;
pub(crate) use crate::analysis::classes::{
    Base, Classes, Descriptor, Lookup, MemberKind, Role, Scope,
};
pub(crate) use crate::analysis::dataclasses::{
    Default as DataclassDefault, Field as DataclassField,
};
pub(crate) use crate::analysis::dynamic::Uses;
pub(crate) use crate::analysis::enums::{Enumeration, Given as EnumGiven};
pub(crate) use crate::analysis::exceptions::Attribute as ExceptionAttribute;
pub(crate) use crate::analysis::iterables::Form;
pub(crate) use crate::analysis::rebinding::Rebound;
use crate::analysis::{
    self, Model as AnalysisModel, class_patterns, closure, decorators, flow, managers, named,
    rebinding,
};
#[cfg(test)]
pub(crate) use crate::analysis::{Purpose, open};
use crate::db::TranspilerDb;
use crate::diagnostics;
use crate::hir::dunder::Dunder;
use crate::library;
use crate::program;
pub(crate) use crate::program::{Binding, FunctionRead, Module, Program, Root, Source};
use crate::rust_type::{self, RustType, UnsupportedType};

/// Opaque semantic model handle passed through `codegen/` without importing `ty_*`.
pub(crate) type Model<'db> = AnalysisModel<'db>;

/// Opaque Python module name handle passed through `codegen` without importing `ty_*`.
pub(crate) type ModuleName = ty_module_resolver::ModuleName;

/// Opaque file handle passed through `codegen` without importing `ruff_db`.
pub(crate) type File = RuffFile;

/// Opaque system path handle passed through `codegen` without importing `ruff_db`.
pub(crate) type SystemPath = RuffSystemPath;

/// Opaque owned system path passed through `codegen` without importing `ruff_db`.
pub(crate) type SystemPathBuf = RuffSystemPathBuf;

/// Opaque Python version passed through `codegen` without importing `ruff_python_ast`.
pub(crate) type PythonVersion = ruff_python_ast::PythonVersion;

/// Return the source text of `module`.
pub(crate) fn module_source_text(module: &Module<'_>) -> String {
    source::source_text(module.model.db(), module.model.file()).to_string()
}

/// Report whether `name` is a Python builtin in the given minor release.
pub(crate) fn is_python_builtin(name: &str, minor: u8) -> bool {
    stdlib_builtins::is_python_builtin(name, minor, false)
}

/// Report whether `name` is a valid Python identifier.
pub(crate) fn is_identifier(name: &str) -> bool {
    identifiers::is_identifier(name)
}

/// Return whether `module` mentions `StopIteration`.
pub(crate) fn names_stop_iteration(module: &Module<'_>) -> bool {
    analysis::exceptions::names_stop_iteration(&module.model, module.parsed.suite())
}

/// Return the dynamic (`Any`) expression uses for `module`.
pub(crate) fn dynamic_uses<'db>(
    program: &Program<'db>,
    classes: &Classes<'_, 'db>,
    module: usize,
) -> Uses<'db> {
    analysis::dynamic::uses(program, classes, module)
}

/// Return the dynamic module loads found in `module`.
pub(crate) fn module_loads<'db>(
    module: &Module<'db>,
    resolver: ty_module_resolver::ResolverEnvironment<'db>,
) -> Vec<program::Load> {
    program::loads(&module.model, resolver, &module.dead)
        .into_iter()
        .map(|(_, load)| load)
        .collect()
}

/// Return the imported module names referenced by doctests in `module`.
pub(crate) fn doctest_imported_names(
    db: &TranspilerDb,
    module: &Module<'_>,
    version: PythonVersion,
) -> Vec<ModuleName> {
    let importing = module.model.file();
    program::doctests::imports(module.parsed.suite(), &module.dead, version)
        .into_iter()
        .flat_map(|(stmt, _)| program::imported_names(db, importing, &stmt))
        .collect()
}

/// Return whether any module in `programs` imports `doctest`.
pub(crate) fn runs_doctests(programs: &[Program<'_>]) -> bool {
    programs
        .iter()
        .flat_map(|program| &program.modules)
        .any(|module| program::doctests::runs(module.parsed.suite(), &module.dead))
}

/// Return the `(module_name, range)` pairs for runtime imports in `module`.
pub(crate) fn runtime_import_names<'a>(module: &'a Module<'_>) -> Vec<(&'a str, Span)> {
    let mut found = Vec::new();
    for (stmt, _) in program::runtime_imports(module.parsed.suite(), &module.dead) {
        match stmt {
            Stmt::Import(import) => {
                found.extend(
                    import
                        .names
                        .iter()
                        .map(|alias| (alias.name.as_str(), alias.span())),
                );
            }
            Stmt::ImportFrom(import) if import.level == 0 => {
                found.extend(
                    import
                        .module
                        .iter()
                        .map(|name| (name.as_str(), name.span())),
                );
            }
            _ => {}
        }
    }
    found
}

/// Construct an owned semantic model for `module` in `program`.
pub(crate) fn module_model<'db>(program: &Program<'db>, module: usize) -> Model<'db> {
    let model = &program.modules[module].model;
    Model::new(model.db(), model.program_file())
}

/// Read-only semantic context for resolving queries within a module.
pub(crate) struct Context<'a, 'db> {
    pub(crate) program: &'a Program<'db>,
    pub(crate) module: usize,
    pub(crate) model: &'a Model<'db>,
    pub(crate) classes: &'a Classes<'a, 'db>,
    pub(crate) class: Option<usize>,
    pub(crate) defining: Option<usize>,
}

impl<'a, 'db> Context<'a, 'db> {
    pub(crate) fn location(&self, offset: Offset) -> String {
        let position =
            diagnostics::position(self.model.db(), self.model.file(), offset.into_text_size());
        format!("{}:{position}", self.program.modules[self.module].path)
    }

    pub(crate) fn python(&self) -> HirPythonVersion {
        let db = self.model.db();
        ops::from_python_version(self.model.program_file().program(db).python_version(db))
    }

    pub(crate) fn python_type<'e>(&self, expr: impl Into<ExprRef<'e>>) -> String {
        expr.into().inferred_type(self.model).map_or_else(
            || "unknown".to_owned(),
            |ty| {
                ty.display(self.model.db(), &self.model.program_environment())
                    .to_string()
            },
        )
    }

    pub(crate) fn rust_type(&self, ty: Type<'db>) -> Result<RustType, UnsupportedType> {
        let classes = self.program.classes.scope(self.defining.or(self.class));
        let environment = self.model.program_environment();
        rust_type::to_rust_type(self.model.db(), &environment, classes, ty)
    }

    pub(crate) fn ty(&self, node: &(impl InferredType + Spanned)) -> Result<RustType> {
        let ty = node
            .inferred_type(self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(node.start())))?;
        if managers::opaque_type(self.model, ty)
            && self.exit_parameter(node.span().into_text_range())
        {
            return Ok(RustType::Exception.optional());
        }
        self.rust_type(ty)
            .with_context(|| self.location(node.start()))
    }

    pub(crate) fn enumeration(&self, expr: &Expr) -> Option<&'a Enumeration<'a, 'db>> {
        let ty = expr.inferred_type(self.model)?;
        let (class, true) = self.classes.exact(self.model, ty, self.class)? else {
            return None;
        };
        self.classes.entries[class].enumeration.as_ref()
    }

    // Report whether `range` is a parameter that holds the exception of an
    // `__exit__` method in place of its class or traceback: its annotation, or a
    // read of it in the method.
    fn exit_parameter(&self, range: TextRange) -> bool {
        let Some(class) = self.defining.or(self.class) else {
            return false;
        };
        let class = &self.classes.entries[class];
        if class.module != self.module {
            return false;
        }
        let exit = class.statement.body.iter().find_map(|statement| {
            statement
                .as_function_def_stmt()
                .filter(|def| def.name.parse::<Dunder>().is_ok_and(Dunder::exits))
                .filter(|def| def.span().into_text_range().contains_range(range))
        });
        let Some(exit) = exit else {
            return false;
        };
        let source = source::source_text(self.model.db(), self.model.file());
        exit.parameters
            .iter_non_variadic_params()
            .filter_map(|param| Some((param.name(), param.annotation()?)))
            .filter(|(_, annotation)| managers::opaque_annotation(self.model, annotation))
            .any(|(name, annotation)| {
                annotation.span().into_text_range() == range || name.as_str() == &source[range]
            })
    }

    pub(crate) fn is_never(&self, expr: ExprNode<'_>) -> bool {
        analysis::never(self.model, expr.0)
    }

    pub(crate) fn is_builtin(&self, expr: ExprNode<'_>, name: &str) -> bool {
        analysis::builtin(self.model, expr.0, name)
    }

    pub(crate) fn named_builtin(&self, expr: ExprNode<'_>) -> Option<Builtin> {
        analysis::named_builtin(self.model, expr.0)
    }

    pub(crate) fn builtin_class(&self, expr: ExprNode<'_>) -> Option<&'static str> {
        analysis::builtin_class(self.model, expr.0)
    }

    pub(crate) fn is_super(&self, expr: ExprNode<'_>) -> bool {
        analysis::is_super(self.model, expr.0)
    }

    pub(crate) fn is_str_class_method(&self, expr: ExprNode<'_>) -> bool {
        builtins::str_class_method(self.model, expr.0)
    }

    pub(crate) fn is_param_spec_attribute(&self, expr: ExprNode<'_>) -> bool {
        expr.inferred_type(self.model)
            .is_some_and(|ty| rust_type::is_param_spec_attribute(self.model.db(), ty))
    }

    pub(crate) fn function_free_names(&self, def: FunctionDefNode<'_>) -> Vec<String> {
        let parsed = &self.program.modules[self.module].parsed;
        closure::free_names(self.model, parsed, def.0)
            .into_iter()
            .map(|free| free.name.id.to_string())
            .collect()
    }

    pub(crate) fn function_defers(&self, def: FunctionDefNode<'_>) -> bool {
        self.class
            .zip(self.defining)
            .is_some_and(|(concrete, owner)| {
                analysis::classes::defers(self.program, self.classes, concrete, owner, def.0)
            })
    }

    pub(crate) fn function_role(&self, defining: usize, def: FunctionDefNode<'_>) -> Role {
        self.classes.role_of(defining, def.0).1
    }

    pub(crate) fn function_has_descriptor(&self, def: FunctionDefNode<'_>) -> bool {
        decorators::descriptor(self.model, def.0).is_some()
    }

    pub(crate) fn function_returns_none(&self, def: FunctionDefNode<'_>) -> bool {
        types::returns_none(self, def.0)
    }

    pub(crate) fn function_yields(&self, def: FunctionDefNode<'_>) -> bool {
        let _ = self;
        analysis::yields(def.0)
    }

    pub(crate) fn function_returns_value(&self, def: FunctionDefNode<'_>) -> bool {
        let _ = self;
        analysis::returns_value(def.0)
    }

    pub(crate) fn function_always_returns(&self, def: FunctionDefNode<'_>) -> bool {
        flow::always_returns(self.model, &def.0.body)
    }

    pub(crate) fn function_declared_globals(&self, def: FunctionDefNode<'_>) -> HashSet<String> {
        let _ = self;
        rebinding::declared_globals(def.0)
    }

    pub(crate) fn function_stores_name(&self, def: FunctionDefNode<'_>, name: &str) -> bool {
        let _ = self;
        def.0
            .body
            .iter()
            .any(|stmt| analysis::stored_names(stmt).contains(&name))
    }

    pub(crate) fn lambda_unfixed(&self, lambda: LambdaNode<'a>) -> Option<NameNode<'a>> {
        let parsed = &self.program.modules[self.module].parsed;
        closure::unfixed(self.model, parsed, lambda.0).map(NameNode)
    }

    pub(crate) fn generator_shared_reads(
        &self,
        generator: GeneratorNode<'_>,
    ) -> Vec<OwnedNameNode> {
        let parsed = &self.program.modules[self.module].parsed;
        closure::shared(self.model, parsed, generator.0)
            .into_iter()
            .map(|shared| OwnedNameNode(shared.reads[0].clone()))
            .collect()
    }

    pub(crate) fn awaits_in(
        &self,
        generators: &[ComprehensionNode<'_>],
        elements: &[ExprNode<'_>],
    ) -> bool {
        let _ = self;
        let clauses: Vec<_> = generators.iter().map(|g| g.0.clone()).collect();
        let elts: Vec<_> = elements.iter().map(|e| e.0).collect();
        analysis::awaits_in(&clauses, &elts)
    }

    pub(crate) fn is_steady_binding(&self, bindings: &[OwnedNameNode], name: NameNode<'_>) -> bool {
        let read = name.inferred_type(self.model);
        let environment = self.model.program_environment();
        bindings.iter().all(|binding| {
            binding
                .0
                .inferred_type(self.model)
                .zip(read)
                .is_some_and(|(bound, read)| {
                    bound.is_assignable_to(self.model.db(), &environment, read)
                })
        })
    }

    pub(crate) fn pattern_capture_type(&self, name: &str, range: Span) -> RustType {
        struct Reads<'e> {
            name: &'e str,
            found: Vec<&'e ExprName>,
        }
        impl<'e> Visitor<'e> for Reads<'e> {
            fn visit_expr(&mut self, expr: &'e Expr) {
                if let Expr::Name(name) = expr
                    && name.ctx.is_load()
                    && name.id.as_str() == self.name
                {
                    self.found.push(name);
                }
                visitor::walk_expr(self, expr);
            }
        }
        let range = range.into_text_range();
        let db = self.model.db();
        let parsed = &self.program.modules[self.module].parsed;
        let mut reads = Reads {
            name,
            found: Vec::new(),
        };
        reads.visit_body(parsed.suite());
        reads
            .found
            .into_iter()
            .filter(|read| {
                self.model
                    .reaching_definitions(read)
                    .is_some_and(|reaching| {
                        reaching.definitions().iter().any(|definition| {
                            definition.file(db) == self.model.file()
                                && definition.focus_range(db, parsed).span().into_text_range()
                                    == range
                        })
                    })
            })
            .map(|read| self.ty(read).unwrap_or(RustType::Value))
            .reduce(RustType::join)
            .unwrap_or(RustType::Value)
    }

    pub(crate) fn pattern_captures<'e>(&self, pattern: PatternNode<'e>) -> Vec<(&'e str, Span)> {
        let _ = self;
        named::captures(pattern.0)
            .into_iter()
            .map(|id| (id.id.as_str(), id.span()))
            .collect()
    }

    pub(crate) fn class_pattern_is_builtin(&self, cls: ExprNode<'_>) -> bool {
        let builtin = self.program.builtin_source(self.module, cls.0);
        builtin.is_some_and(|(module, class)| {
            analysis::builtin_class(&self.program.modules[module].model, class).is_some()
        })
    }

    pub(crate) fn class_pattern_attributes<'e>(
        &self,
        class: usize,
        pattern: MatchClassNode<'e>,
    ) -> Result<Vec<(String, PatternNode<'e>)>> {
        let attributes = class_patterns::attributes(self.classes, class, pattern.0)
            .map_err(|unsupported| anyhow!(unsupported.message()))?;
        Ok(attributes
            .into_iter()
            .map(|(name, pat)| (name, PatternNode(pat)))
            .collect())
    }

    pub(crate) fn class_pattern_keywords<'e>(
        &self,
        pattern: MatchClassNode<'e>,
    ) -> Vec<(String, PatternNode<'e>)> {
        let _ = self;
        class_patterns::keywords(pattern.0)
            .map(|(name, pat)| (name, PatternNode(pat)))
            .collect()
    }

    pub(crate) fn is_marker_decorator(&self, decorator: DecoratorNode<'_>) -> bool {
        decorators::marks(self.model, decorator.0)
    }

    pub(crate) fn annotations_evaluated(&self, python: HirPythonVersion) -> bool {
        let suite = self.program.modules[self.module].parsed.suite();
        analysis::annotations(suite, python) == analysis::Annotations::Evaluated
    }

    pub(crate) fn is_module_level(&self, name: NameNode<'_>) -> bool {
        analysis::module_level(self.model, name.0)
    }

    pub(crate) fn is_valued_type(&self, name: &str) -> bool {
        let definitions = analysis::global_definitions(self.model, name);
        definitions.len() > 1
            && definitions
                .iter()
                .any(|&definition| !self.program.binds_alias(definition))
    }

    pub(crate) fn package_binds_name(&self, package: usize, name: &str) -> bool {
        let suite = self.program.modules[package].parsed.suite();
        suite.iter().any(|stmt| {
            let (aliases, from) = match stmt {
                Stmt::Import(import) => (&import.names, false),
                Stmt::ImportFrom(import) => (&import.names, true),
                _ => return false,
            };
            aliases
                .iter()
                .any(|alias| program::bound_name(alias, from) == name)
        })
    }

    pub(crate) fn assert_passes(&self, assert: AssertNode<'_>) -> bool {
        analysis::passes(self.model, assert.0)
    }

    pub(crate) fn expr_is_false(&self, expr: ExprNode<'_>) -> bool {
        let _ = self;
        flow::is_false(expr.0)
    }

    pub(crate) fn clauses_diverge(&self, clauses: TryNode<'_>) -> bool {
        flow::clauses_diverge(self.model, clauses.0)
    }

    pub(crate) fn stmt_slice_runs(&self, stmts: StmtSliceNode<'_>) -> bool {
        flow::runs(self.model, stmts.0)
    }

    pub(crate) fn stmt_slice_deletions<'e>(&self, stmts: StmtSliceNode<'e>) -> HashSet<&'e str> {
        let _ = self;
        analysis::deletions::within(stmts.0)
    }

    pub(crate) fn try_pre_finally_deletions<'e>(&self, clauses: TryNode<'e>) -> Vec<&'e str> {
        let _ = self;
        let mut names = Vec::new();
        for body in flow::clauses_before_finally(clauses.0) {
            names.extend(analysis::deletions::within(body));
        }
        names
    }

    pub(crate) fn with_diverges_within(
        &self,
        statement: WithNode<'_>,
        rest: &[WithItemNode<'_>],
    ) -> bool {
        let offset = statement.0.items.len() - rest.len();
        flow::diverges_within(self.model, statement.0, &statement.0.items[offset..])
    }

    pub(crate) fn manager_suppresses(&self, expr: ExprNode<'_>, is_async: bool) -> bool {
        managers::suppresses(self.model, expr.0, is_async)
    }

    pub(crate) fn named_exceptions<'e>(&self, classes: ExprNode<'e>) -> Vec<ExprNode<'e>> {
        let _ = self;
        analysis::exceptions::named(classes.0)
            .iter()
            .map(ExprNode)
            .collect()
    }

    pub(crate) fn accepts_name(
        &self,
        definer: usize,
        def: FunctionDefNode<'_>,
        owner: usize,
    ) -> bool {
        classes::accepts_name(self, definer, def.0, owner)
    }

    pub(crate) fn named_bound<'e>(
        &self,
        expr: ExprNode<'e>,
        outcome: Option<bool>,
    ) -> HashSet<&'e str> {
        let _ = self;
        named::bound(expr.0, outcome)
    }

    pub(crate) fn is_final(&self, name: NameNode<'_>) -> bool {
        analysis::is_final(self.model, name.0)
    }

    pub(crate) fn is_implicit_name(&self, name: NameNode<'_>) -> bool {
        analysis::implicit(self.model, name.0)
    }

    pub(crate) fn is_generic_base(&self, expr: ExprNode<'_>) -> bool {
        analysis::classes::generic_base(self.model, expr.0)
    }

    pub(crate) fn is_unreachable(&self, range: Span) -> bool {
        analysis::unreachable(self.model, range.into_text_range())
    }

    pub(crate) fn reads_alias_name(&self, name: NameNode<'_>) -> bool {
        self.program.reads_alias_name(self.module, name.0)
    }

    pub(crate) fn module_of(&self, expr: ExprNode<'_>) -> Option<usize> {
        self.program.module_of(self.module, expr.0)
    }

    pub(crate) fn class_defined_by(&self, class: ClassDefNode<'_>) -> usize {
        self.classes.defined_by(self.model, class.0)
    }

    pub(crate) fn method_role_of(&self, class: usize, def: FunctionDefNode<'_>) -> (String, Role) {
        self.classes.role_of(class, def.0)
    }

    pub(crate) fn holds_only_objects(&self, expr: ExprNode<'_>) -> bool {
        let Some(ty) = expr.inferred_type(self.model) else {
            return false;
        };
        let classes = self.program.classes.scope(self.defining.or(self.class));
        let environment = self.model.program_environment();
        rust_type::holds_only_objects(self.model.db(), &environment, classes, ty)
    }

    pub(crate) fn names_class_parameter(&self, name: NameNode<'_>, range: Span) -> bool {
        let parsed = &self.program.modules[self.module].parsed;
        analysis::names_parameter(self.model, parsed, name.0, range.into_text_range())
    }

    pub(crate) fn can_read_class_parameter(
        &self,
        name: NameNode<'_>,
        param_name: &str,
        range: Span,
    ) -> bool {
        let parsed = &self.program.modules[self.module].parsed;
        analysis::can_read_parameter(
            self.model,
            parsed,
            name.0,
            &ruff_python_ast::Identifier::new(param_name.to_owned(), range.into_text_range()),
        )
    }

    pub(crate) fn order_items_from_nodes(
        &self,
        exprs: &[ExprNode<'_>],
    ) -> ordering::OrderItems<'db> {
        let cloned: Vec<_> = exprs.iter().map(|expr| (*expr.0).clone()).collect();
        ordering::OrderItems::from_iterables(self, &cloned)
    }

    pub(crate) fn builtin_class_info(
        &self,
        expr: ExprNode<'_>,
    ) -> Option<(classes::BuiltinClass, bool, bool)> {
        let class = classes::builtin_class(self.model, expr.0)?;
        let is_type = analysis::builtin(self.model, expr.0, "type");
        let is_dict = analysis::builtin_class(self.model, expr.0) == Some("Dict");
        Some((class, is_type, is_dict))
    }

    pub(crate) fn aliased_builtin_class_info(
        &self,
        expr: ExprNode<'_>,
    ) -> Option<(classes::BuiltinClass, bool, bool)> {
        let (module, builtin) = self.program.aliased_builtin(self.module, expr.0)?;
        let model = &self.program.modules[module].model;
        let class = classes::builtin_class(model, builtin)?;
        let is_type = analysis::builtin(model, builtin, "type");
        let is_dict = analysis::builtin_class(model, builtin) == Some("Dict");
        Some((class, is_type, is_dict))
    }

    pub(crate) fn python_type_node(&self, expr: ExprNode<'_>) -> String {
        self.python_type(expr.0)
    }

    pub(crate) fn lambda_walrus_targets<'e>(&self, lambda: LambdaNode<'e>) -> Vec<&'e str> {
        let _ = self;
        named::targets(&lambda.0.body)
            .into_iter()
            .map(|target| target.id.as_str())
            .collect()
    }

    pub(crate) fn stored_names<'b>(&self, stmt: StmtNode<'b>) -> Vec<&'b str> {
        let _ = self;
        analysis::stored_names(stmt.0)
    }

    pub(crate) fn stmt_is_gated(&self, stmt: StmtNode<'_>, gated: &[Span]) -> bool {
        struct Nested(Vec<Span>);
        impl<'e> Visitor<'e> for Nested {
            fn visit_stmt(&mut self, stmt: &'e Stmt) {
                self.0.push(stmt.span());
            }
        }
        let _ = self;
        let mut nested = Nested(Vec::new());
        visitor::walk_stmt(&mut nested, stmt.0);
        let outer = stmt.span();
        gated.iter().any(|&range| {
            range.contains_range(outer)
                || (outer.contains_range(range)
                    && !nested.0.iter().any(|inner| inner.contains_range(range)))
        })
    }

    pub(crate) fn header_target_names(&self, stmt: StmtNode<'_>) -> Vec<String> {
        let _ = self;
        named::header_targets(stmt.0)
            .into_iter()
            .map(|name| name.id.to_string())
            .collect()
    }

    pub(crate) fn is_overload_def(&self, def: FunctionDefNode<'_>) -> bool {
        decorators::overload(self.model, def.0)
    }

    pub(crate) fn is_decorated_def(&self, def: FunctionDefNode<'_>) -> bool {
        decorators::decorated(self.program, self.module, def.0)
    }

    pub(crate) fn running_decorators<'e>(
        &self,
        def: FunctionDefNode<'e>,
    ) -> Vec<DecoratorNode<'e>> {
        decorators::running(self.program, self.module, def.0)
            .into_iter()
            .map(DecoratorNode)
            .collect()
    }

    pub(crate) fn binding_callable_name(&self, module: usize, name: &str) -> Option<(usize, &str)> {
        match self.program.binding(module, name) {
            Binding::Function(source, def) => Some((source, def.name.as_str())),
            Binding::Class(source, class) => Some((source, class.name.as_str())),
            _ => None,
        }
    }

    pub(crate) fn library_function(
        &self,
        func: ExprNode<'_>,
    ) -> Option<&'static library::Function> {
        self.program.library_function(self.module, func.0)
    }

    pub(crate) fn reads_overload(&self, name: NameNode<'_>) -> bool {
        self.program.reads_overload(self.module, name.0)
    }

    pub(crate) fn function_read(&self, expr: ExprNode<'_>) -> FunctionRead {
        self.program.function_read(self.module, expr.0)
    }

    pub(crate) fn is_aliased_builtin(&self, expr: ExprNode<'_>) -> bool {
        self.program.aliased_builtin(self.module, expr.0).is_some()
    }

    pub(crate) fn names_class_statically(&self, expr: ExprNode<'_>) -> bool {
        self.program.names_class_statically(self.module, expr.0)
    }

    pub(crate) fn import_top_level(&self, alias: AliasNode<'_>) -> Vec<usize> {
        self.program.import_top_level(self.module, alias.0)
    }

    pub(crate) fn import_alias(&self, alias: AliasNode<'_>) -> Vec<usize> {
        self.program.import_alias(self.module, alias.0)
    }

    pub(crate) fn import_from(&self, import: ImportFromNode<'_>) -> Vec<usize> {
        self.program.import_from(self.module, import.0)
    }

    pub(crate) fn import_from_alias(
        &self,
        import: ImportFromNode<'_>,
        alias: AliasNode<'_>,
    ) -> Vec<usize> {
        self.program
            .import_from_alias(self.module, import.0, alias.0)
    }

    pub(crate) fn source_index(&self, import: ImportFromNode<'_>) -> Option<usize> {
        self.program.source_index(self.module, import.0)
    }

    pub(crate) fn imports_type_checking(
        &self,
        import: ImportFromNode<'_>,
        alias: AliasNode<'_>,
    ) -> bool {
        let _ = self;
        program::imports_type_checking(import.0, alias.0)
    }

    pub(crate) fn is_object_setattr(&self, func: ExprNode<'_>) -> bool {
        analysis::object_setattr(self.model, func.0)
    }

    pub(crate) fn names_function(&self, name: NameNode<'_>) -> bool {
        analysis::names_function(self.model, name.0)
    }

    pub(crate) fn is_implicit(&self, name: NameNode<'_>) -> bool {
        analysis::implicit(self.model, name.0)
    }

    pub(crate) fn is_overloaded(&self, module: usize, name: &str) -> bool {
        decorators::overloaded(self.program, module, name)
    }

    pub(crate) fn is_overloaded_method(&self, module: usize, owner: usize, name: &str) -> bool {
        decorators::overloaded_method(
            &self.program.modules[module].model,
            self.classes.entries[owner].statement,
            name,
        )
    }

    pub(crate) fn is_descriptor_def(&self, def: FunctionDefNode<'_>) -> bool {
        decorators::descriptor(self.model, def.0).is_some()
    }

    pub(crate) fn class_attribute_type(&self, class: usize, name: &str) -> Option<Type<'db>> {
        class_patterns::attribute_type(self.program, self.classes, class, name)
    }

    pub(crate) fn is_plain_class_attribute(&self, class: usize, name: &str) -> bool {
        class_patterns::plain(self.program, self.classes, class, name)
    }

    pub(crate) fn dataclass_container(&self, expr: ExprNode<'_>) -> Option<&'static str> {
        analysis::dataclasses::container(self.model, expr.0)
    }

    pub(crate) fn loop_deletions<'e>(
        &self,
        body: StmtSliceNode<'e>,
    ) -> (HashSet<&'e str>, HashSet<&'e str>) {
        let model = self.model;
        let deleted = analysis::deletions::in_loop(body.0, &|call| analysis::never(model, call));
        (deleted.repeated, deleted.broken)
    }

    pub(crate) fn async_operation<'e>(
        &self,
        call: CallNode<'e>,
    ) -> Option<(AsyncKind, ExprNode<'e>, Vec<ExprNode<'e>>)> {
        let environment = self.model.program_environment();
        let operation = analysis::asynchronous::operation(self.model, &environment, call.0)?;
        Some((
            operation.kind,
            ExprNode(operation.iterator),
            operation.arguments.iter().map(ExprNode).collect(),
        ))
    }

    pub(crate) fn specializes(&self, expr: ExprNode<'_>) -> bool {
        analysis::classes::specializes(self.model, expr.0)
    }
}
