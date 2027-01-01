//! Typed declaration-level HIR lowered once per program before Rust codegen.
//!
//! Covers module structure, top-level/nested functions, class declarations and
//! methods, module-level globals/constants, and library / C ABI exports.

use std::{ops::Range, ptr, slice, str::FromStr};

use anyhow::Result;
use ruff_python_ast::{Expr, Number, Parameters, Stmt, StmtClassDef, StmtFunctionDef};
use ruff_python_trivia::textwrap;
use ruff_text_size::{Ranged, TextRange};

use super::body::HirBody;
use super::resolve::{
    Context, builtins,
    c_abi::{self, AbiType},
    iteration,
    types::{self as resolve_types, Admitted},
};
use crate::analysis::{
    self,
    classes::{Base, Classes, MemberKind, Role, Scope},
    dataclasses, decorators,
    dunder::Dunder,
};
use crate::exports;
use crate::program::Program;
use crate::rust_type::{Callable, RustType};

/// Lowered declaration tables for an entire Python program.
pub(crate) struct HirProgram<'a> {
    pub(crate) modules: Vec<HirModule<'a>>,
    pub(crate) classes: Vec<HirClass<'a>>,
    pub(crate) exports: Vec<HirExport<'a>>,
}

/// Lowered declaration tables for a single Python module.
pub(crate) struct HirModule<'a> {
    pub(crate) name: String,
    pub(crate) cyclic: bool,
    /// Reachable top-level statements in source order.
    pub(crate) reachable: Vec<&'a Stmt>,
    /// Lowered structured body HIR for top-level module execution.
    pub(crate) body: HirBody<'a>,
    /// Module-scope functions (top-level and in top-level blocks), in source order.
    pub(crate) functions: Vec<HirFunction<'a>>,
    /// Indices into [`HirProgram::classes`] for module-level classes, in source order.
    pub(crate) classes: Vec<usize>,
    /// Indices into [`HirProgram::classes`] for function-local classes.
    pub(crate) local_classes: Vec<usize>,
    /// Module-level global bindings and `Final` constants, in source order.
    pub(crate) globals: Vec<HirGlobal<'a>>,
}

/// Execution kind of a lowered function or method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HirFunctionKind {
    Sync,
    Async { resists_exit: bool },
    Generator,
    AsyncGenerator,
}

impl HirFunctionKind {
    pub(crate) fn is_async(self) -> bool {
        matches!(self, Self::Async { .. } | Self::AsyncGenerator)
    }

    pub(crate) fn yields(self) -> bool {
        matches!(self, Self::Generator | Self::AsyncGenerator)
    }

    pub(crate) fn coroutine_resists_exit(self) -> Option<bool> {
        match self {
            Self::Async { resists_exit } => Some(resists_exit),
            _ => None,
        }
    }
}

/// How a call can pass a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HirParameterKind {
    PositionalOnly,
    Positional,
    KeywordOnly,
    /// `*args`, which holds the other positional arguments.
    Variadic,
    /// `**kwargs`, which holds the other keyword arguments.
    Keywords,
}

impl HirParameterKind {
    pub(crate) fn is_variadic(self) -> bool {
        matches!(self, Self::Variadic | Self::Keywords)
    }
}

/// A lowered parameter of a function or method.
#[derive(Clone)]
pub(crate) struct HirParameter<'a> {
    pub(crate) name: String,
    pub(crate) kind: HirParameterKind,
    /// Lowered parameter type from its annotation, if annotated and supported.
    pub(crate) ty: Option<RustType>,
    /// Extra runtime check required by the annotation, if any.
    pub(crate) admitted: Option<Admitted>,
    pub(crate) annotation: Option<&'a Expr>,
    pub(crate) default: Option<&'a Expr>,
    /// Whether this is the implicit `self` / `cls` parameter of a method.
    pub(crate) is_implicit: bool,
}

/// A lowered return specification of a function or method.
#[derive(Clone)]
pub(crate) struct HirReturn<'a> {
    /// Lowered return type from its annotation, if annotated and supported.
    pub(crate) ty: Option<RustType>,
    pub(crate) annotation: Option<&'a Expr>,
}

impl<'a> HirReturn<'a> {
    pub(crate) fn annotation_node(&self) -> Option<super::nodes::ExprNode<'a>> {
        self.annotation.map(super::nodes::ExprNode)
    }
}

/// A lowered function or method declaration.
#[derive(Clone)]
pub(crate) struct HirFunction<'a> {
    pub(crate) name: String,
    /// Unique key in the module's function table (e.g. `foo`, `C.m`, `f.<locals>.g`).
    pub(crate) key: String,
    /// Statement index in [`HirModule::reachable`] for top-level functions.
    pub(crate) stmt_index: Option<usize>,
    /// Whether the `def` lives inside a nested block (`if`, `try`, etc.).
    pub(crate) block: bool,
    pub(crate) kind: HirFunctionKind,
    pub(crate) role: Option<Role>,
    pub(crate) decorated: bool,
    pub(crate) exported: bool,
    pub(crate) params: Vec<HirParameter<'a>>,
    pub(crate) returns: HirReturn<'a>,
    /// Functions defined directly or in blocks inside this function's body.
    pub(crate) nested: Vec<HirFunction<'a>>,
    /// Lowered structured body HIR for this function.
    pub(crate) body: HirBody<'a>,
    /// Original AST node, retained for signature/diagnostic metadata.
    pub(crate) def: &'a StmtFunctionDef,
}

impl<'a> HirFunction<'a> {
    pub(crate) fn def_node(&self) -> super::nodes::FunctionDefNode<'a> {
        super::nodes::FunctionDefNode(self.def)
    }
}

/// Semantic role of a lowered class declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HirClassRole {
    Plain,
    Dataclass { frozen: bool, slots: bool },
    Enum,
    Exception,
    Metaclass,
}

/// A lowered class field declaration (dataclass field or annotated class attribute).
#[derive(Clone, Debug)]
#[allow(dead_code)] // Typed declaration metadata for lowered classes.
pub(crate) struct HirField<'a> {
    pub(crate) name: String,
    pub(crate) ty: Option<RustType>,
    pub(crate) keyword_only: bool,
    pub(crate) has_default: bool,
    pub(crate) annotation: Option<&'a Expr>,
}

/// A lowered class declaration.
pub(crate) struct HirClass<'a> {
    pub(crate) index: usize,
    #[allow(dead_code)]
    pub(crate) name: String,
    pub(crate) key: String,
    pub(crate) stmt_index: Option<usize>,
    pub(crate) role: HirClassRole,
    /// Program class indices in this class's direct bases.
    #[allow(dead_code)]
    pub(crate) base_classes: Vec<usize>,
    /// Built-in exception bases, if any.
    pub(crate) exception_bases: Vec<&'static str>,
    /// Lowered fields (dataclass fields or declared class attributes).
    #[allow(dead_code)]
    pub(crate) fields: Vec<HirField<'a>>,
    /// Methods declared in the class body, in source order (excluding `@overload` stubs).
    pub(crate) methods: Vec<HirFunction<'a>>,
    /// Original AST node for the class declaration.
    #[allow(dead_code)]
    pub(crate) statement: &'a StmtClassDef,
}

/// A compile-time constant literal for a `Final` module global.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HirLiteral {
    Int(i64),
    Float(f64),
    Bool(bool),
    String(String),
}

/// A module-level global binding or `Final` constant.
pub(crate) struct HirGlobal<'a> {
    pub(crate) name: String,
    #[allow(dead_code)]
    pub(crate) ty: Option<RustType>,
    pub(crate) is_final: bool,
    pub(crate) literal: Option<HirLiteral>,
    pub(crate) stmt_index: usize,
    #[allow(dead_code)]
    pub(crate) stmt: &'a Stmt,
}

/// A lowered parameter of an exported library / C ABI function.
pub(crate) struct HirExportParam<'a> {
    pub(crate) name: String,
    pub(crate) kind: HirParameterKind,
    pub(crate) annotation: Option<&'a Expr>,
    pub(crate) default: Option<&'a Expr>,
    pub(crate) c_abi_type: Option<AbiType>,
}

/// A lowered library / C ABI export entry from the entry module.
pub(crate) struct HirExport<'a> {
    /// 0-based position among exports, used to name C ABI default getters.
    pub(crate) position: usize,
    pub(crate) name: String,
    pub(crate) symbol: String,
    /// Dedented Python docstring extracted from the function body.
    pub(crate) doc: String,
    /// Byte range of the function header (`def ... -> ...`) in the entry module source.
    pub(crate) header_range: Range<usize>,
    pub(crate) has_variadic: bool,
    pub(crate) params: Vec<HirExportParam<'a>>,
    pub(crate) returns_annotation: Option<&'a Expr>,
    pub(crate) c_abi_return: Option<AbiType>,
    pub(crate) def: &'a StmtFunctionDef,
}

impl<'a> HirExport<'a> {
    pub(crate) fn non_variadic_params(&self) -> impl Iterator<Item = &HirExportParam<'a>> {
        self.params.iter().filter(|param| !param.kind.is_variadic())
    }
}

impl<'a> HirProgram<'a> {
    /// Lower all module, function, class, global, and export declarations once.
    pub(crate) fn lower(
        program: &'a Program<'_>,
        classes: &Classes<'a, '_>,
        library: bool,
    ) -> Self {
        let mut hir_classes: Vec<HirClass<'a>> = classes
            .entries
            .iter()
            .enumerate()
            .map(|(index, _)| lower_class(program, classes, index))
            .collect();

        let mut modules = Vec::with_capacity(program.modules.len());
        for module_index in 0..program.modules.len() {
            modules.push(lower_module(
                program,
                classes,
                &mut hir_classes,
                module_index,
                library,
            ));
        }

        let exports = lower_exports(program);

        Self {
            modules,
            classes: hir_classes,
            exports,
        }
    }
}

/// The key of a function in the body of `class`, whose signature the class's
/// module holds. Each accessor of a property has its own.
pub(crate) fn method_key(class: &str, name: &str, role: Role) -> String {
    match role {
        Role::Setter => format!("{class}.{name}.setter"),
        Role::Deleter => format!("{class}.{name}.deleter"),
        _ => format!("{class}.{name}"),
    }
}

/// The key of a function defined in the function with key `outer`, which no
/// Python name can spell.
pub(crate) fn nested_key(outer: &str, name: &str) -> String {
    format!("{outer}.<locals>.{name}")
}

/// The kind of the parameter at `index` among those that are not variadic.
pub(crate) fn parameter_kind(parameters: &Parameters, index: usize) -> HirParameterKind {
    if index < parameters.posonlyargs.len() {
        HirParameterKind::PositionalOnly
    } else if index < parameters.posonlyargs.len() + parameters.args.len() {
        HirParameterKind::Positional
    } else {
        HirParameterKind::KeywordOnly
    }
}

/// Lower a parameter annotation to its native [`RustType`], preserving
/// borrowed `Callable` signatures.
pub(crate) fn annotation_type(ctx: &Context<'_, '_>, annotation: &Expr) -> Result<RustType> {
    let Some(callable) = analysis::callable_annotation(ctx.model, annotation) else {
        return ctx.ty(annotation);
    };
    let Some(params) = callable.params else {
        return Ok(RustType::Function);
    };
    let params = params
        .iter()
        .map(|param| ctx.ty(param).map(iteration::boundary))
        .collect::<Result<Vec<_>>>()?;
    let returns = iteration::boundary(ctx.ty(callable.returns)?);
    Ok(RustType::Callable(Callable::intern(params, returns)))
}

pub(crate) fn annotation_node_type(
    ctx: &Context<'_, '_>,
    annotation: super::nodes::ExprNode<'_>,
) -> Result<RustType> {
    annotation_type(ctx, annotation.0)
}

/// Lower a parameter type that outlives the call (default, generator, coroutine).
pub(crate) fn held_type(ty: RustType) -> RustType {
    match ty {
        RustType::Callable(_) => RustType::Function,
        other => other,
    }
}

/// Extract and dedent a function's docstring, if its first statement is a string literal.
pub(crate) fn documentation(def: &StmtFunctionDef) -> String {
    match def.body.first() {
        Some(Stmt::Expr(stmt)) => match stmt.value.as_ref() {
            Expr::StringLiteral(string) => {
                let text = string.value.to_str();
                let (summary, body) = text.split_once('\n').unwrap_or((text, ""));
                format!("{}\n{}", summary.trim(), textwrap::dedent(body))
                    .trim()
                    .to_owned()
            }
            _ => String::new(),
        },
        _ => String::new(),
    }
}

fn lower_module<'a>(
    program: &'a Program<'_>,
    classes: &Classes<'a, '_>,
    hir_classes: &mut [HirClass<'a>],
    module_index: usize,
    library: bool,
) -> HirModule<'a> {
    let module = &program.modules[module_index];
    let model = &module.model;
    let reachable = analysis::reachable(model, module.parsed.suite());
    let ctx = Context {
        program,
        module: module_index,
        model,
        classes,
        class: None,
        defining: None,
    };

    let mut functions = Vec::new();
    let mut module_classes = Vec::new();
    let mut globals = Vec::new();

    for (stmt_index, &stmt) in reachable.iter().enumerate() {
        if let Stmt::ClassDef(class) = stmt {
            let class_index = classes.defined_by(model, class);
            hir_classes[class_index].stmt_index = Some(stmt_index);
            module_classes.push(class_index);
        }

        collect_globals(&ctx, stmt, stmt_index, &mut globals);

        let body = slice::from_ref(stmt);
        for def in analysis::scope_functions(model, body) {
            let key = def.name.to_string();
            let block = !direct(body, def);
            let top = !block;
            let exported = library && module_index == 0 && top && exports::selected(program, def);
            functions.push(lower_function(
                &ctx,
                def,
                key,
                Some(stmt_index),
                block,
                None,
                exported,
            ));
        }
    }

    let local_classes = classes
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.module == module_index && matches!(entry.scope, Scope::Function))
        .map(|(index, _)| index)
        .collect();

    let body = HirBody::lower(&ctx, module.parsed.suite());

    HirModule {
        name: module.name.clone(),
        cyclic: module.cyclic,
        reachable,
        body,
        functions,
        classes: module_classes,
        local_classes,
        globals,
    }
}

fn lower_class<'a>(
    program: &'a Program<'_>,
    classes: &Classes<'a, '_>,
    index: usize,
) -> HirClass<'a> {
    let entry = &classes.entries[index];
    let module = &program.modules[entry.module];
    let model = &module.model;
    let ctx = Context {
        program,
        module: entry.module,
        model,
        classes,
        class: Some(index),
        defining: Some(index),
    };

    let exception_bases = classes.exceptions(index);
    let role = if classes.is_metaclass(index) {
        HirClassRole::Metaclass
    } else if entry.enumeration.is_some() {
        HirClassRole::Enum
    } else if let Some(dc) = &entry.dataclass {
        HirClassRole::Dataclass {
            frozen: dc.frozen,
            slots: dc.slots,
        }
    } else if !exception_bases.is_empty() {
        HirClassRole::Exception
    } else {
        HirClassRole::Plain
    };

    let base_classes = entry
        .bases
        .iter()
        .filter_map(|base| match base {
            Base::Class(base_index) => Some(*base_index),
            _ => None,
        })
        .collect();

    let fields = if let Some(dc) = &entry.dataclass {
        dc.fields
            .iter()
            .map(|field| HirField {
                name: field.name.clone(),
                ty: annotation_type(&ctx, field.annotation).ok(),
                keyword_only: field.keyword_only,
                has_default: !matches!(field.default, dataclasses::Default::Required),
                annotation: Some(field.annotation),
            })
            .collect()
    } else {
        entry
            .members
            .iter()
            .filter_map(|member| match member.kind {
                MemberKind::Declaration => Some(HirField {
                    name: member.name.clone(),
                    ty: None,
                    keyword_only: false,
                    has_default: false,
                    annotation: None,
                }),
                _ => None,
            })
            .collect()
    };

    let methods = entry
        .statement
        .body
        .iter()
        .filter(|stmt| !analysis::unreachable(model, stmt.range()))
        .filter_map(Stmt::as_function_def_stmt)
        .filter(|def| !decorators::overload(model, def))
        .map(|def| {
            let (name, method_role) = classes.role_of(index, def);
            let key = method_key(&entry.key, &name, method_role);
            lower_function(&ctx, def, key, None, false, Some(method_role), false)
        })
        .collect();

    HirClass {
        index,
        name: entry.statement.name.to_string(),
        key: entry.key.clone(),
        stmt_index: None,
        role,
        base_classes,
        exception_bases,
        fields,
        methods,
        statement: entry.statement,
    }
}

fn lower_function<'a>(
    ctx: &Context<'_, '_>,
    def: &'a StmtFunctionDef,
    key: String,
    stmt_index: Option<usize>,
    block: bool,
    role: Option<Role>,
    exported: bool,
) -> HirFunction<'a> {
    let yields = analysis::yields(def);
    let kind = match (def.is_async, yields) {
        (false, false) => HirFunctionKind::Sync,
        (true, false) => HirFunctionKind::Async {
            resists_exit: analysis::resists_exit(def),
        },
        (false, true) => HirFunctionKind::Generator,
        (true, true) => HirFunctionKind::AsyncGenerator,
    };

    let implicit = role.is_some_and(|role| role != Role::Static);
    let args = &def.parameters;
    let mut params = Vec::new();
    for (index, param) in args.iter_non_variadic_params().enumerate() {
        let param_kind = parameter_kind(args, index);
        let is_implicit = implicit && index == 0;
        let annotation = param.parameter.annotation.as_deref();
        let default = param.default.as_deref();
        let (ty, admitted) = if is_implicit {
            (None, None)
        } else if let Some(annotation) = annotation {
            let ty = annotation_type(ctx, annotation).ok().map(|ty| {
                if yields || def.is_async || default.is_some() {
                    held_type(ty)
                } else {
                    ty
                }
            });
            let admitted = resolve_types::admitted(ctx, annotation);
            (ty, admitted)
        } else {
            (None, None)
        };
        params.push(HirParameter {
            name: param.name().to_string(),
            kind: param_kind,
            ty,
            admitted,
            annotation,
            default,
            is_implicit,
        });
    }
    for (param, param_kind, ty) in [
        (&args.vararg, HirParameterKind::Variadic, RustType::Tuple),
        (&args.kwarg, HirParameterKind::Keywords, RustType::Dict),
    ] {
        if let Some(param) = param {
            params.push(HirParameter {
                name: param.name.to_string(),
                kind: param_kind,
                ty: Some(ty),
                admitted: None,
                annotation: param.annotation.as_deref(),
                default: None,
                is_implicit: false,
            });
        }
    }

    let returns_annotation = def.returns.as_deref();
    let returns_ty = returns_annotation
        .and_then(|annotation| lower_return_type(ctx, def, annotation, role).ok());
    let returns = HirReturn {
        ty: returns_ty,
        annotation: returns_annotation,
    };

    let decorated = decorators::decorated(ctx.program, ctx.module, def);

    let nested = analysis::scope_functions(ctx.model, &def.body)
        .into_iter()
        .map(|nested_def| {
            let nested_key = nested_key(&key, &nested_def.name);
            let nested_block = !direct(&def.body, nested_def);
            lower_function(ctx, nested_def, nested_key, None, nested_block, None, false)
        })
        .collect();

    let body = HirBody::lower(ctx, &def.body);

    HirFunction {
        name: def.name.to_string(),
        key,
        stmt_index,
        block,
        kind,
        role,
        decorated,
        exported,
        params,
        returns,
        nested,
        body,
        def,
    }
}

fn lower_return_type(
    ctx: &Context<'_, '_>,
    def: &StmtFunctionDef,
    annotation: &Expr,
    role: Option<Role>,
) -> Result<RustType> {
    let returns = if analysis::never(ctx.model, annotation) {
        RustType::None
    } else {
        ctx.ty(annotation)?
    };
    let deferrable =
        role == Some(Role::Method) && Dunder::from_str(&def.name).is_ok_and(Dunder::can_defer);
    let defers = deferrable
        && ctx
            .class
            .zip(ctx.defining)
            .is_some_and(|(concrete, owner)| {
                analysis::classes::defers(ctx.program, ctx.classes, concrete, owner, def)
            });
    Ok(if defers { returns.optional() } else { returns })
}

fn collect_globals<'a>(
    ctx: &Context<'_, '_>,
    stmt: &'a Stmt,
    stmt_index: usize,
    globals: &mut Vec<HirGlobal<'a>>,
) {
    match stmt {
        Stmt::AnnAssign(assign) => {
            let Expr::Name(name) = assign.target.as_ref() else {
                return;
            };
            let is_final = analysis::is_final(ctx.model, name);
            let literal = assign.value.as_deref().and_then(extract_literal);
            let ty = ctx
                .ty(assign.annotation.as_ref())
                .ok()
                .or_else(|| assign.value.as_deref().and_then(|v| ctx.ty(v).ok()));
            globals.push(HirGlobal {
                name: name.id.to_string(),
                ty,
                is_final,
                literal,
                stmt_index,
                stmt,
            });
        }
        Stmt::Assign(assign) => {
            let ty = ctx.ty(assign.value.as_ref()).ok();
            for target in &assign.targets {
                let Expr::Name(name) = target else {
                    continue;
                };
                globals.push(HirGlobal {
                    name: name.id.to_string(),
                    ty,
                    is_final: false,
                    literal: None,
                    stmt_index,
                    stmt,
                });
            }
        }
        _ => {}
    }
}

fn extract_literal(expr: &Expr) -> Option<HirLiteral> {
    if let Some(value) = builtins::signed_literal(expr) {
        return Some(HirLiteral::Int(value));
    }
    Some(match expr {
        Expr::NumberLiteral(n) if let Number::Float(f) = n.value => HirLiteral::Float(f),
        Expr::BooleanLiteral(b) => HirLiteral::Bool(b.value),
        Expr::StringLiteral(s) => HirLiteral::String(s.value.to_str().to_owned()),
        _ => return None,
    })
}

fn lower_exports<'a>(program: &'a Program<'_>) -> Vec<HirExport<'a>> {
    let module = &program.modules[0];
    if !module.parsed.has_valid_syntax() {
        return Vec::new();
    }
    exports::functions(program)
        .enumerate()
        .map(|(position, def)| {
            let args = &def.parameters;
            let mut params = Vec::new();
            for (index, param) in args.iter_non_variadic_params().enumerate() {
                let annotation = param.parameter.annotation.as_deref();
                let c_abi_type =
                    annotation.and_then(|ann| c_abi::annotation_type(&module.model, ann));
                params.push(HirExportParam {
                    name: param.name().to_string(),
                    kind: parameter_kind(args, index),
                    annotation,
                    default: param.default.as_deref(),
                    c_abi_type,
                });
            }
            for (param, kind) in [
                (&args.vararg, HirParameterKind::Variadic),
                (&args.kwarg, HirParameterKind::Keywords),
            ] {
                if let Some(param) = param {
                    params.push(HirExportParam {
                        name: param.name.to_string(),
                        kind,
                        annotation: param.annotation.as_deref(),
                        default: None,
                        c_abi_type: None,
                    });
                }
            }
            let returns_annotation = def.returns.as_deref();
            let c_abi_return =
                returns_annotation.and_then(|ann| c_abi::annotation_type(&module.model, ann));
            let end = returns_annotation.map_or(def.parameters.end(), Ranged::end);
            let header_range = TextRange::new(def.start(), end).to_std_range();
            HirExport {
                position,
                name: def.name.to_string(),
                symbol: format!("ferropy_{}_{}", module.name, def.name),
                doc: documentation(def),
                header_range,
                has_variadic: args.vararg.is_some() || args.kwarg.is_some(),
                params,
                returns_annotation,
                c_abi_return,
                def,
            }
        })
        .collect()
}

fn direct(body: &[Stmt], def: &StmtFunctionDef) -> bool {
    body.iter().any(|stmt| {
        stmt.as_function_def_stmt()
            .is_some_and(|found| ptr::eq(found, def))
    })
}

#[cfg(test)]
mod tests;
