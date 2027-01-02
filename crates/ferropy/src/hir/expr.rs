//! Recursive, arena-backed expression HIR lowering into [`ferropy_hir::expr`].

use la_arena::Arena;
use ruff_python_ast::{
    ConversionFlag, Expr, FStringPartRef, InterpolatedStringElement, InterpolatedStringElements,
};
use ruff_text_size::Ranged;

pub(crate) use ferropy_hir::expr::{ExprId, HirConversion, HirExpr, HirExprNode, HirFStringPart};

use super::arena::NodeArena;
use super::nodes;
use super::ops;
use super::resolve::Context;
use super::span::{Span, SpanExt};

/// Lower `expr` into `arena` one level deep without recursing into child
/// subexpressions (children are stored as leaf nodes carrying their AST
/// handle). Used when an expression emitter has only a raw `&Expr` without
/// an enclosing [`HirBody`](super::body::HirBody).
#[allow(dead_code)]
pub(crate) fn lower_shallow<'a>(
    nodes_arena: &mut NodeArena<'a>,
    arena: &mut Arena<HirExprNode>,
    expr: &'a Expr,
) -> ExprId {
    let kind = lower_kind(
        nodes_arena,
        arena,
        expr,
        &mut |nodes_arena, arena, child| alloc_leaf(nodes_arena, arena, child),
    );
    arena.alloc(HirExprNode {
        range: Span::from_text_range(expr.range()),
        ty: None,
        kind,
        ast: nodes_arena.intern_expr(expr),
    })
}

/// Recursively lower `expr` and its subexpressions into `arena`.
pub(crate) fn lower_expr<'a>(
    ctx: &Context<'_, '_>,
    nodes_arena: &mut NodeArena<'a>,
    arena: &mut Arena<HirExprNode>,
    expr: &'a Expr,
) -> ExprId {
    let ty = ctx.ty(expr).ok();
    let kind = lower_kind(
        nodes_arena,
        arena,
        expr,
        &mut |nodes_arena, arena, child| lower_expr(ctx, nodes_arena, arena, child),
    );
    arena.alloc(HirExprNode {
        range: Span::from_text_range(expr.range()),
        ty,
        kind,
        ast: nodes_arena.intern_expr(expr),
    })
}

#[allow(dead_code)]
fn alloc_leaf<'a>(
    nodes_arena: &mut NodeArena<'a>,
    arena: &mut Arena<HirExprNode>,
    child: &'a Expr,
) -> ExprId {
    arena.alloc(HirExprNode {
        range: Span::from_text_range(child.range()),
        ty: None,
        kind: HirExpr::Unsupported,
        ast: nodes_arena.intern_expr(child),
    })
}

fn lower_kind<'a, F>(
    nodes_arena: &mut NodeArena<'a>,
    arena: &mut Arena<HirExprNode>,
    expr: &'a Expr,
    child: &mut F,
) -> HirExpr
where
    F: FnMut(&mut NodeArena<'a>, &mut Arena<HirExprNode>, &'a Expr) -> ExprId,
{
    match expr {
        Expr::Name(name) => HirExpr::Name {
            id: name.id.to_string(),
            raw: nodes_arena.intern_name(name),
        },
        Expr::NumberLiteral(lit) => HirExpr::Number(nodes::number_from_ast(&lit.value)),
        Expr::StringLiteral(lit) => HirExpr::String(nodes_arena.intern_string(lit)),
        Expr::BytesLiteral(lit) => HirExpr::Bytes(nodes_arena.intern_bytes(lit)),
        Expr::BooleanLiteral(lit) => HirExpr::Bool(lit.value),
        Expr::NoneLiteral(_) => HirExpr::None,
        Expr::EllipsisLiteral(_) => HirExpr::Ellipsis,
        Expr::UnaryOp(unary) => HirExpr::UnaryOp {
            op: ops::from_unary_op(unary.op),
            operand: child(nodes_arena, arena, &unary.operand),
            raw: nodes_arena.intern_unary_op(unary),
        },
        Expr::BinOp(binary) => HirExpr::BinOp {
            left: child(nodes_arena, arena, &binary.left),
            op: ops::from_operator(binary.op),
            right: child(nodes_arena, arena, &binary.right),
            raw: nodes_arena.intern_bin_op(binary),
        },
        Expr::BoolOp(boolean) => HirExpr::BoolOp {
            op: ops::from_bool_op(boolean.op),
            values: lower_slice(nodes_arena, arena, &boolean.values, child),
            raw: nodes_arena.intern_bool_op(boolean),
        },
        Expr::Compare(cmp) => HirExpr::Compare {
            ops: cmp.ops.iter().copied().map(ops::from_cmp_op).collect(),
            operands: lower_slice(nodes_arena, arena, &cmp.operands, child),
            raw: nodes_arena.intern_compare(cmp),
        },
        Expr::If(choice) => HirExpr::IfExp {
            test: child(nodes_arena, arena, &choice.test),
            body: child(nodes_arena, arena, &choice.body),
            orelse: child(nodes_arena, arena, &choice.orelse),
            raw: nodes_arena.intern_if_exp(choice),
        },
        Expr::Named(named) => HirExpr::Named {
            target: child(nodes_arena, arena, &named.target),
            value: child(nodes_arena, arena, &named.value),
            raw: nodes_arena.intern_named_expr(named),
        },
        Expr::List(list) => HirExpr::List {
            elts: lower_slice(nodes_arena, arena, &list.elts, child),
            raw: nodes_arena.intern_list(list),
        },
        Expr::Tuple(tuple) => HirExpr::Tuple {
            elts: lower_slice(nodes_arena, arena, &tuple.elts, child),
            raw: nodes_arena.intern_tuple(tuple),
        },
        Expr::Set(set) => HirExpr::Set {
            elts: lower_slice(nodes_arena, arena, &set.elts, child),
            raw: nodes_arena.intern_set(set),
        },
        Expr::Dict(dict) => HirExpr::Dict {
            items: dict
                .items
                .iter()
                .map(|item| {
                    (
                        item.key.as_ref().map(|key| child(nodes_arena, arena, key)),
                        child(nodes_arena, arena, &item.value),
                    )
                })
                .collect(),
            raw: nodes_arena.intern_dict(dict),
        },
        _ => lower_compound_kind(nodes_arena, arena, expr, child),
    }
}

fn lower_compound_kind<'a, F>(
    nodes_arena: &mut NodeArena<'a>,
    arena: &mut Arena<HirExprNode>,
    expr: &'a Expr,
    child: &mut F,
) -> HirExpr
where
    F: FnMut(&mut NodeArena<'a>, &mut Arena<HirExprNode>, &'a Expr) -> ExprId,
{
    match expr {
        Expr::Subscript(sub) => HirExpr::Subscript {
            value: child(nodes_arena, arena, &sub.value),
            slice: child(nodes_arena, arena, &sub.slice),
            raw: nodes_arena.intern_subscript(sub),
        },
        Expr::Slice(slice) => HirExpr::Slice {
            lower: slice.lower.as_deref().map(|e| child(nodes_arena, arena, e)),
            upper: slice.upper.as_deref().map(|e| child(nodes_arena, arena, e)),
            step: slice.step.as_deref().map(|e| child(nodes_arena, arena, e)),
        },
        Expr::Attribute(attr) => HirExpr::Attribute {
            value: child(nodes_arena, arena, &attr.value),
            attr: attr.attr.to_string(),
            raw: nodes_arena.intern_attr(attr),
        },
        Expr::Call(call) => HirExpr::Call {
            func: child(nodes_arena, arena, &call.func),
            args: lower_slice(nodes_arena, arena, &call.arguments.args, child),
            keywords: call
                .arguments
                .keywords
                .iter()
                .map(|kw| child(nodes_arena, arena, &kw.value))
                .collect(),
            raw: nodes_arena.intern_call(call),
        },
        Expr::Lambda(lambda) => HirExpr::Lambda {
            body: child(nodes_arena, arena, &lambda.body),
            raw: nodes_arena.intern_lambda(lambda),
        },
        Expr::Await(awaited) => HirExpr::Await {
            value: child(nodes_arena, arena, &awaited.value),
            raw: nodes_arena.intern_await(awaited),
        },
        Expr::Yield(item) => HirExpr::Yield {
            value: item.value.as_deref().map(|e| child(nodes_arena, arena, e)),
            raw: nodes_arena.intern_yield(item),
        },
        Expr::YieldFrom(delegation) => HirExpr::YieldFrom {
            value: child(nodes_arena, arena, &delegation.value),
            raw: nodes_arena.intern_yield_from(delegation),
        },
        Expr::FString(fstring) => {
            let mut parts = Vec::new();
            for part in &fstring.value {
                match part {
                    FStringPartRef::Literal(literal) => {
                        parts.push(HirFStringPart::Literal(literal.value.to_string()));
                    }
                    FStringPartRef::FString(part) => {
                        lower_fstring_elements(
                            nodes_arena,
                            arena,
                            &part.elements,
                            child,
                            &mut parts,
                        );
                    }
                }
            }
            HirExpr::FString { parts }
        }
        Expr::Starred(starred) => HirExpr::Starred {
            value: child(nodes_arena, arena, &starred.value),
            raw: nodes_arena.intern_starred(starred),
        },
        Expr::ListComp(comp) => HirExpr::ListComp {
            elt: child(nodes_arena, arena, &comp.elt),
            raw: nodes_arena.intern_list_comp(comp),
        },
        Expr::SetComp(comp) => HirExpr::SetComp {
            elt: child(nodes_arena, arena, &comp.elt),
            raw: nodes_arena.intern_set_comp(comp),
        },
        Expr::DictComp(comp) => HirExpr::DictComp {
            key: comp
                .key
                .as_deref()
                .map(|key| child(nodes_arena, arena, key)),
            value: child(nodes_arena, arena, &comp.value),
            raw: nodes_arena.intern_dict_comp(comp),
        },
        Expr::Generator(gen_expr) => HirExpr::GeneratorExp {
            elt: child(nodes_arena, arena, &gen_expr.elt),
            raw: nodes_arena.intern_generator(gen_expr),
        },
        _ => HirExpr::Unsupported,
    }
}

fn lower_fstring_elements<'a, F>(
    nodes_arena: &mut NodeArena<'a>,
    arena: &mut Arena<HirExprNode>,
    elements: &'a InterpolatedStringElements,
    child: &mut F,
    parts: &mut Vec<HirFStringPart>,
) where
    F: FnMut(&mut NodeArena<'a>, &mut Arena<HirExprNode>, &'a Expr) -> ExprId,
{
    for element in elements {
        match element {
            InterpolatedStringElement::Literal(literal) => {
                parts.push(HirFStringPart::Literal(literal.value.to_string()));
            }
            InterpolatedStringElement::Interpolation(field) => {
                let expr = child(nodes_arena, arena, &field.expression);
                let debug_text = field
                    .debug_text
                    .as_ref()
                    .map(|debug| debug.as_str().to_owned());
                let conversion = match field.conversion {
                    ConversionFlag::None => HirConversion::None,
                    ConversionFlag::Str => HirConversion::Str,
                    ConversionFlag::Repr => HirConversion::Repr,
                    ConversionFlag::Ascii => HirConversion::Ascii,
                };
                let format_spec = field.format_spec.as_deref().map(|spec| {
                    let mut spec_parts = Vec::new();
                    lower_fstring_elements(
                        nodes_arena,
                        arena,
                        &spec.elements,
                        child,
                        &mut spec_parts,
                    );
                    spec_parts
                });
                parts.push(HirFStringPart::Field {
                    expr,
                    debug_text,
                    conversion,
                    format_spec,
                });
            }
        }
    }
}

fn lower_slice<'a, F>(
    nodes_arena: &mut NodeArena<'a>,
    arena: &mut Arena<HirExprNode>,
    exprs: &'a [Expr],
    child: &mut F,
) -> Vec<ExprId>
where
    F: FnMut(&mut NodeArena<'a>, &mut Arena<HirExprNode>, &'a Expr) -> ExprId,
{
    exprs
        .iter()
        .map(|expr| child(nodes_arena, arena, expr))
        .collect()
}

#[cfg(test)]
mod tests;
