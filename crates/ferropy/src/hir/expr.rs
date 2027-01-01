//! Recursive, arena-backed expression HIR (`HirExprNode`, `HirExpr`, `ExprId`).
//!
//! Lowers `ruff_python_ast::Expr` trees recursively into `la_arena::Arena`
//! nodes with resolved [`RustType`] metadata and typed child [`ExprId`]
//! indices, so HIR passes (`hir::ownership`) and Rust emission (`codegen/expr`)
//! dispatch on `HirExpr` rather than raw Python AST nodes.

use la_arena::{Arena, Idx};
use ruff_python_ast::{
    ConversionFlag, Expr, ExprAttribute, ExprAwait, ExprBinOp, ExprBoolOp, ExprBytesLiteral,
    ExprCall, ExprCompare, ExprDict, ExprDictComp, ExprGenerator, ExprIf, ExprLambda, ExprList,
    ExprListComp, ExprName, ExprNamed, ExprNumberLiteral, ExprSet, ExprSetComp, ExprStarred,
    ExprStringLiteral, ExprSubscript, ExprTuple, ExprUnaryOp, ExprYield, ExprYieldFrom,
    FStringPartRef, InterpolatedStringElement, InterpolatedStringElements,
};
use ruff_text_size::Ranged;

use super::ops::{self, HirBoolOp, HirCmpOp, HirOperator, HirUnaryOp};
use super::resolve::Context;
use super::span::{Span, SpanExt};
use crate::rust_type::RustType;

/// Typed index into a [`HirBody`](super::body::HirBody) expression arena.
pub(crate) type ExprId<'a> = Idx<HirExprNode<'a>>;

/// A lowered expression node stored in a `la_arena::Arena`.
#[derive(Clone)]
pub(crate) struct HirExprNode<'a> {
    pub(crate) range: Span,
    pub(crate) ty: Option<RustType>,
    pub(crate) kind: HirExpr<'a>,
    pub(crate) ast: &'a Expr,
}

/// Conversion flag on an f-string interpolation field (`!s`, `!r`, `!a`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HirConversion {
    None,
    Str,
    Repr,
    Ascii,
}

/// One lowered part of an f-string or its format specification.
#[derive(Clone)]
pub(crate) enum HirFStringPart<'a> {
    Literal(String),
    Field {
        expr: ExprId<'a>,
        debug_text: Option<String>,
        conversion: HirConversion,
        format_spec: Option<Vec<HirFStringPart<'a>>>,
    },
}

/// Recursive expression kinds lowered into [`HirExprNode`].
#[derive(Clone)]
#[allow(dead_code)] // Fields support HIR analysis passes and codegen dispatch.
pub(crate) enum HirExpr<'a> {
    Name(&'a ExprName),
    Number(&'a ExprNumberLiteral),
    String(&'a ExprStringLiteral),
    Bytes(&'a ExprBytesLiteral),
    Bool(bool),
    None,
    Ellipsis,
    UnaryOp {
        op: HirUnaryOp,
        operand: ExprId<'a>,
        raw: &'a ExprUnaryOp,
    },
    BinOp {
        left: ExprId<'a>,
        op: HirOperator,
        right: ExprId<'a>,
        raw: &'a ExprBinOp,
    },
    BoolOp {
        op: HirBoolOp,
        values: Vec<ExprId<'a>>,
        raw: &'a ExprBoolOp,
    },
    Compare {
        ops: Vec<HirCmpOp>,
        operands: Vec<ExprId<'a>>,
        raw: &'a ExprCompare,
    },
    IfExp {
        test: ExprId<'a>,
        body: ExprId<'a>,
        orelse: ExprId<'a>,
        raw: &'a ExprIf,
    },
    Named {
        target: ExprId<'a>,
        value: ExprId<'a>,
        raw: &'a ExprNamed,
    },
    List {
        elts: Vec<ExprId<'a>>,
        raw: &'a ExprList,
    },
    Tuple {
        elts: Vec<ExprId<'a>>,
        raw: &'a ExprTuple,
    },
    Set {
        elts: Vec<ExprId<'a>>,
        raw: &'a ExprSet,
    },
    Dict {
        items: Vec<(Option<ExprId<'a>>, ExprId<'a>)>,
        raw: &'a ExprDict,
    },
    Subscript {
        value: ExprId<'a>,
        slice: ExprId<'a>,
        raw: &'a ExprSubscript,
    },
    Slice {
        lower: Option<ExprId<'a>>,
        upper: Option<ExprId<'a>>,
        step: Option<ExprId<'a>>,
    },
    Attribute {
        value: ExprId<'a>,
        attr: &'a str,
        raw: &'a ExprAttribute,
    },
    Call {
        func: ExprId<'a>,
        args: Vec<ExprId<'a>>,
        keywords: Vec<ExprId<'a>>,
        raw: &'a ExprCall,
    },
    Lambda {
        body: ExprId<'a>,
        raw: &'a ExprLambda,
    },
    Await {
        value: ExprId<'a>,
        raw: &'a ExprAwait,
    },
    Yield {
        value: Option<ExprId<'a>>,
        raw: &'a ExprYield,
    },
    YieldFrom {
        value: ExprId<'a>,
        raw: &'a ExprYieldFrom,
    },
    FString {
        parts: Vec<HirFStringPart<'a>>,
    },
    Starred {
        value: ExprId<'a>,
        raw: &'a ExprStarred,
    },
    ListComp {
        elt: ExprId<'a>,
        raw: &'a ExprListComp,
    },
    SetComp {
        elt: ExprId<'a>,
        raw: &'a ExprSetComp,
    },
    DictComp {
        key: Option<ExprId<'a>>,
        value: ExprId<'a>,
        raw: &'a ExprDictComp,
    },
    GeneratorExp {
        elt: ExprId<'a>,
        raw: &'a ExprGenerator,
    },
    Unsupported,
}

impl HirExpr<'_> {
    /// Whether this expression is a scalar literal that needs no ownership wrapper.
    pub(crate) fn is_literal(&self) -> bool {
        matches!(
            self,
            Self::Number(_) | Self::Bool(_) | Self::String(_) | Self::Bytes(_) | Self::None
        )
    }

    /// Whether this expression allocates a fresh container value.
    pub(crate) fn is_allocation(&self) -> bool {
        matches!(
            self,
            Self::List { .. } | Self::Dict { .. } | Self::Tuple { .. }
        )
    }
}

/// Lower `expr` into `arena` one level deep without recursing into child
/// subexpressions (children are stored as leaf nodes carrying their `ast`
/// reference). Used when an expression emitter has only a raw `&Expr` without
/// an enclosing [`HirBody`](super::body::HirBody).
pub(crate) fn lower_shallow<'a>(arena: &mut Arena<HirExprNode<'a>>, expr: &'a Expr) -> ExprId<'a> {
    let kind = lower_kind(arena, expr, &mut alloc_leaf);
    arena.alloc(HirExprNode {
        range: Span::from_text_range(expr.range()),
        ty: None,
        kind,
        ast: expr,
    })
}

/// Recursively lower `expr` and its subexpressions into `arena`.
pub(crate) fn lower_expr<'a>(
    ctx: &Context<'_, '_>,
    arena: &mut Arena<HirExprNode<'a>>,
    expr: &'a Expr,
) -> ExprId<'a> {
    let ty = ctx.ty(expr).ok();
    let kind = lower_kind(arena, expr, &mut |arena, child| {
        lower_expr(ctx, arena, child)
    });
    arena.alloc(HirExprNode {
        range: Span::from_text_range(expr.range()),
        ty,
        kind,
        ast: expr,
    })
}

fn alloc_leaf<'a>(arena: &mut Arena<HirExprNode<'a>>, child: &'a Expr) -> ExprId<'a> {
    arena.alloc(HirExprNode {
        range: Span::from_text_range(child.range()),
        ty: None,
        kind: HirExpr::Unsupported,
        ast: child,
    })
}

fn lower_kind<'a, F>(
    arena: &mut Arena<HirExprNode<'a>>,
    expr: &'a Expr,
    child: &mut F,
) -> HirExpr<'a>
where
    F: FnMut(&mut Arena<HirExprNode<'a>>, &'a Expr) -> ExprId<'a>,
{
    match expr {
        Expr::Name(name) => HirExpr::Name(name),
        Expr::NumberLiteral(lit) => HirExpr::Number(lit),
        Expr::StringLiteral(lit) => HirExpr::String(lit),
        Expr::BytesLiteral(lit) => HirExpr::Bytes(lit),
        Expr::BooleanLiteral(lit) => HirExpr::Bool(lit.value),
        Expr::NoneLiteral(_) => HirExpr::None,
        Expr::EllipsisLiteral(_) => HirExpr::Ellipsis,
        Expr::UnaryOp(unary) => HirExpr::UnaryOp {
            op: ops::from_unary_op(unary.op),
            operand: child(arena, &unary.operand),
            raw: unary,
        },
        Expr::BinOp(binary) => HirExpr::BinOp {
            left: child(arena, &binary.left),
            op: ops::from_operator(binary.op),
            right: child(arena, &binary.right),
            raw: binary,
        },
        Expr::BoolOp(boolean) => HirExpr::BoolOp {
            op: ops::from_bool_op(boolean.op),
            values: lower_slice(arena, &boolean.values, child),
            raw: boolean,
        },
        Expr::Compare(cmp) => HirExpr::Compare {
            ops: cmp.ops.iter().copied().map(ops::from_cmp_op).collect(),
            operands: lower_slice(arena, &cmp.operands, child),
            raw: cmp,
        },
        Expr::If(choice) => HirExpr::IfExp {
            test: child(arena, &choice.test),
            body: child(arena, &choice.body),
            orelse: child(arena, &choice.orelse),
            raw: choice,
        },
        Expr::Named(named) => HirExpr::Named {
            target: child(arena, &named.target),
            value: child(arena, &named.value),
            raw: named,
        },
        Expr::List(list) => HirExpr::List {
            elts: lower_slice(arena, &list.elts, child),
            raw: list,
        },
        Expr::Tuple(tuple) => HirExpr::Tuple {
            elts: lower_slice(arena, &tuple.elts, child),
            raw: tuple,
        },
        Expr::Set(set) => HirExpr::Set {
            elts: lower_slice(arena, &set.elts, child),
            raw: set,
        },
        Expr::Dict(dict) => HirExpr::Dict {
            items: dict
                .items
                .iter()
                .map(|item| {
                    (
                        item.key.as_ref().map(|key| child(arena, key)),
                        child(arena, &item.value),
                    )
                })
                .collect(),
            raw: dict,
        },
        _ => lower_compound_kind(arena, expr, child),
    }
}

fn lower_compound_kind<'a, F>(
    arena: &mut Arena<HirExprNode<'a>>,
    expr: &'a Expr,
    child: &mut F,
) -> HirExpr<'a>
where
    F: FnMut(&mut Arena<HirExprNode<'a>>, &'a Expr) -> ExprId<'a>,
{
    match expr {
        Expr::Subscript(sub) => HirExpr::Subscript {
            value: child(arena, &sub.value),
            slice: child(arena, &sub.slice),
            raw: sub,
        },
        Expr::Slice(slice) => HirExpr::Slice {
            lower: slice.lower.as_deref().map(|e| child(arena, e)),
            upper: slice.upper.as_deref().map(|e| child(arena, e)),
            step: slice.step.as_deref().map(|e| child(arena, e)),
        },
        Expr::Attribute(attr) => HirExpr::Attribute {
            value: child(arena, &attr.value),
            attr: attr.attr.as_str(),
            raw: attr,
        },
        Expr::Call(call) => HirExpr::Call {
            func: child(arena, &call.func),
            args: lower_slice(arena, &call.arguments.args, child),
            keywords: call
                .arguments
                .keywords
                .iter()
                .map(|kw| child(arena, &kw.value))
                .collect(),
            raw: call,
        },
        Expr::Lambda(lambda) => HirExpr::Lambda {
            body: child(arena, &lambda.body),
            raw: lambda,
        },
        Expr::Await(awaited) => HirExpr::Await {
            value: child(arena, &awaited.value),
            raw: awaited,
        },
        Expr::Yield(item) => HirExpr::Yield {
            value: item.value.as_deref().map(|e| child(arena, e)),
            raw: item,
        },
        Expr::YieldFrom(delegation) => HirExpr::YieldFrom {
            value: child(arena, &delegation.value),
            raw: delegation,
        },
        Expr::FString(fstring) => {
            let mut parts = Vec::new();
            for part in &fstring.value {
                match part {
                    FStringPartRef::Literal(literal) => {
                        parts.push(HirFStringPart::Literal(literal.value.to_string()));
                    }
                    FStringPartRef::FString(part) => {
                        lower_fstring_elements(arena, &part.elements, child, &mut parts);
                    }
                }
            }
            HirExpr::FString { parts }
        }
        Expr::Starred(starred) => HirExpr::Starred {
            value: child(arena, &starred.value),
            raw: starred,
        },
        Expr::ListComp(comp) => HirExpr::ListComp {
            elt: child(arena, &comp.elt),
            raw: comp,
        },
        Expr::SetComp(comp) => HirExpr::SetComp {
            elt: child(arena, &comp.elt),
            raw: comp,
        },
        Expr::DictComp(comp) => HirExpr::DictComp {
            key: comp.key.as_deref().map(|key| child(arena, key)),
            value: child(arena, &comp.value),
            raw: comp,
        },
        Expr::Generator(gen_expr) => HirExpr::GeneratorExp {
            elt: child(arena, &gen_expr.elt),
            raw: gen_expr,
        },
        _ => HirExpr::Unsupported,
    }
}

fn lower_fstring_elements<'a, F>(
    arena: &mut Arena<HirExprNode<'a>>,
    elements: &'a InterpolatedStringElements,
    child: &mut F,
    parts: &mut Vec<HirFStringPart<'a>>,
) where
    F: FnMut(&mut Arena<HirExprNode<'a>>, &'a Expr) -> ExprId<'a>,
{
    for element in elements {
        match element {
            InterpolatedStringElement::Literal(literal) => {
                parts.push(HirFStringPart::Literal(literal.value.to_string()));
            }
            InterpolatedStringElement::Interpolation(field) => {
                let expr = child(arena, &field.expression);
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
                    lower_fstring_elements(arena, &spec.elements, child, &mut spec_parts);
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
    arena: &mut Arena<HirExprNode<'a>>,
    exprs: &'a [Expr],
    child: &mut F,
) -> Vec<ExprId<'a>>
where
    F: FnMut(&mut Arena<HirExprNode<'a>>, &'a Expr) -> ExprId<'a>,
{
    exprs.iter().map(|expr| child(arena, expr)).collect()
}

#[cfg(test)]
mod tests;
