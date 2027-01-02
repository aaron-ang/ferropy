//! Typed declaration-level HIR lowering into [`ferropy_hir::decl`].

use std::{ptr, slice, str::FromStr};

use anyhow::Result;
use ruff_python_ast::{Expr, Number, Parameters, Stmt, StmtFunctionDef};
use ruff_python_trivia::textwrap;
use ruff_text_size::{Ranged, TextRange};

#[allow(unused_imports)]
pub(crate) use ferropy_hir::decl::{
    HirClass, HirClassRole, HirExport, HirExportParam, HirField, HirFunction, HirFunctionKind,
    HirGlobal, HirLiteral, HirModule, HirParameter, HirParameterKind, HirProgram, HirReturn,
    held_type, method_key, nested_key,
};

use super::arena::NodeArena;
use super::body;
use super::nodes::ExprNode;
use super::resolve::{
    Context, builtins, c_abi, iteration,
    types::{self as resolve_types},
};
use super::span::{Span, SpanExt};
use crate::analysis::{
    self,
    classes::{Base, Classes, MemberKind, Role, Scope},
    dataclasses, decorators,
};
use crate::exports;
use crate::hir::dunder::Dunder;
use crate::program::Program;
use crate::rust_type::{Callable, RustType};

/// Lower all module, function, class, global, and export declarations once,
/// returning the frontend-independent [`HirProgram`] alongside its [`NodeArena`].
pub(crate) fn lower<'a>(
    program: &'a Program<'_>,
    classes: &Classes<'a, '_>,
    library: bool,
) -> (HirProgram, NodeArena<'a>) {
    let mut arena = NodeArena::default();
    let mut hir_classes: Vec<HirClass> = classes
        .entries
        .iter()
        .enumerate()
        .map(|(index, _)| lower_class(program, classes, &mut arena, index))
        .collect();

    let mut modules = Vec::with_capacity(program.modules.len());
    for module_index in 0..program.modules.len() {
        modules.push(lower_module(
            program,
            classes,
            &mut arena,
            &mut hir_classes,
            module_index,
            library,
        ));
    }

    let exports = lower_exports(program, &mut arena);

    (
        HirProgram {
            modules,
            classes: hir_classes,
            exports,
        },
        arena,
    )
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

#[allow(dead_code)]
pub(crate) fn annotation_node_type(
    ctx: &Context<'_, '_>,
    annotation: ExprNode<'_>,
) -> Result<RustType> {
    annotation_type(ctx, annotation.0)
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
    arena: &mut NodeArena<'a>,
    hir_classes: &mut [HirClass],
    module_index: usize,
    library: bool,
) -> HirModule {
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

        collect_globals(&ctx, arena, stmt, stmt_index, &mut globals);

        let body = slice::from_ref(stmt);
        for def in analysis::scope_functions(model, body) {
            let key = def.name.to_string();
            let block = !direct(body, def);
            let top = !block;
            let exported = library && module_index == 0 && top && exports::selected(program, def);
            functions.push(lower_function(
                &ctx,
                arena,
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

    let body = body::lower(&ctx, arena, module.parsed.suite());
    let reachable = reachable
        .into_iter()
        .map(|stmt| arena.intern_stmt(stmt))
        .collect();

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
    arena: &mut NodeArena<'a>,
    index: usize,
) -> HirClass {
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
                annotation: Some(arena.intern_expr(field.annotation)),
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
            lower_function(&ctx, arena, def, key, None, false, Some(method_role), false)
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
        statement: arena.intern_class_def(entry.statement),
    }
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "function declaration lowering inputs"
)]
fn lower_function<'a>(
    ctx: &Context<'_, '_>,
    arena: &mut NodeArena<'a>,
    def: &'a StmtFunctionDef,
    key: String,
    stmt_index: Option<usize>,
    block: bool,
    role: Option<Role>,
    exported: bool,
) -> HirFunction {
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
            annotation: annotation.map(|expr| arena.intern_expr(expr)),
            default: default.map(|expr| arena.intern_expr(expr)),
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
                annotation: param
                    .annotation
                    .as_deref()
                    .map(|expr| arena.intern_expr(expr)),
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
        annotation: returns_annotation.map(|expr| arena.intern_expr(expr)),
    };

    let decorated = decorators::decorated(ctx.program, ctx.module, def);

    let nested = analysis::scope_functions(ctx.model, &def.body)
        .into_iter()
        .map(|nested_def| {
            let nested_key = nested_key(&key, &nested_def.name);
            let nested_block = !direct(&def.body, nested_def);
            lower_function(
                ctx,
                arena,
                nested_def,
                nested_key,
                None,
                nested_block,
                None,
                false,
            )
        })
        .collect();

    let body = body::lower(ctx, arena, &def.body);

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
        def: arena.intern_function_def(def),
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
    arena: &mut NodeArena<'a>,
    stmt: &'a Stmt,
    stmt_index: usize,
    globals: &mut Vec<HirGlobal>,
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
                stmt: arena.intern_stmt(stmt),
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
                    stmt: arena.intern_stmt(stmt),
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

fn lower_exports<'a>(program: &'a Program<'_>, arena: &mut NodeArena<'a>) -> Vec<HirExport> {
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
                let default = param.default.as_deref();
                let c_abi_type =
                    annotation.and_then(|ann| c_abi::annotation_type(&module.model, ann));
                params.push(HirExportParam {
                    name: param.name().to_string(),
                    kind: parameter_kind(args, index),
                    annotation: annotation.map(|expr| arena.intern_expr(expr)),
                    default: default.map(|expr| arena.intern_expr(expr)),
                    default_is_none_literal: default
                        .is_some_and(|expr| matches!(expr, Expr::NoneLiteral(_))),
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
                        annotation: param
                            .annotation
                            .as_deref()
                            .map(|expr| arena.intern_expr(expr)),
                        default: None,
                        default_is_none_literal: false,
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
                name_range: Span::from_text_range(def.name.range()),
                symbol: format!("ferropy_{}_{}", module.name, def.name),
                doc: documentation(def),
                header_range,
                has_variadic: args.vararg.is_some() || args.kwarg.is_some(),
                params,
                returns_annotation: returns_annotation.map(|expr| arena.intern_expr(expr)),
                c_abi_return,
                def: arena.intern_function_def(def),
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
