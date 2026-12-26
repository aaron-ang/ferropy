//! Name the Python constructs the emitter never translates, whatever their
//! types, and whether a milestone plans each one.

use ruff_python_ast::{
    CmpOp, Comprehension, Expr, ExprGenerator, ExprList, ExprListComp, ExprSetComp, ExprTuple,
    Keyword, Operator, Stmt, StmtFunctionDef, UnaryOp,
};

/// A construct the emitter does not translate.
#[derive(Debug)]
pub(crate) struct Unsupported {
    construct: String,
    planned: bool,
}

impl Unsupported {
    pub(crate) fn new(construct: impl Into<String>, planned: bool) -> Self {
        Self {
            construct: construct.into(),
            planned,
        }
    }

    pub(crate) fn message(&self) -> String {
        let yet = if self.planned { " yet" } else { "" };
        format!("{} is not supported{yet}", self.construct)
    }
}

const PLANNED: bool = true;
const UNPLANNED: bool = false;

/// Name an unsupported statement. Checks that need the statement's context,
/// such as where a function is defined, belong to the validator.
pub(crate) fn statement(stmt: &Stmt) -> Option<Unsupported> {
    let unsupported = |construct: &str, planned| Some(Unsupported::new(construct, planned));
    match stmt {
        Stmt::Try(clauses) if clauses.is_star => unsupported("`except*` clause", PLANNED),
        Stmt::With(_) => unsupported("`with` statement", PLANNED),
        Stmt::TypeAlias(_) => unsupported("`type` alias", UNPLANNED),
        Stmt::ImportFrom(import) if import.names.iter().any(|alias| &alias.name == "*") => {
            unsupported("`import *`", UNPLANNED)
        }
        Stmt::Expr(s)
            if !matches!(
                *s.value,
                Expr::Call(_) | Expr::Named(_) | Expr::Yield(_) | Expr::YieldFrom(_)
            ) && !inert(&s.value) =>
        {
            unsupported(
                "expression statement other than a call or a `yield`",
                UNPLANNED,
            )
        }
        Stmt::AugAssign(assign) if !translated(assign.op) => {
            unsupported(&format!("`{}=` operator", assign.op.as_str()), UNPLANNED)
        }
        // An attribute's annotation declares it for ty only.
        Stmt::AnnAssign(assign) if assign.target.is_attribute_expr() => None,
        Stmt::AnnAssign(assign) if !assign.target.is_name_expr() => {
            unsupported("annotated assignment to an item", UNPLANNED)
        }
        Stmt::For(stmt) if stmt.is_async => unsupported("`async for` loop", UNPLANNED),
        Stmt::FunctionDef(def) if !def.is_async && !def.decorator_list.is_empty() => {
            unsupported("decorator", PLANNED)
        }
        Stmt::FunctionDef(def) => function(def),
        _ => None,
    }
}

// Name the construct a function's definition uses that the emitter never
// translates.
fn function(def: &StmtFunctionDef) -> Option<Unsupported> {
    let unsupported = |construct: &str| Some(Unsupported::new(construct, UNPLANNED));
    let mut variables = def.type_params.iter().flat_map(|list| list.iter());
    if def.is_async {
        unsupported("`async` function")
    } else if variables.any(|variable| !variable.is_type_var()) {
        unsupported("`ParamSpec` or `TypeVarTuple` type parameter")
    } else {
        None
    }
}

/// Name the construct a method's definition uses that the emitter never
/// translates. The class report covers its decorators.
pub(crate) fn method(def: &StmtFunctionDef) -> Option<Unsupported> {
    if def.type_params.is_some() {
        Some(Unsupported::new(
            "type parameter list of a method",
            UNPLANNED,
        ))
    } else {
        function(def)
    }
}

// A keyword argument the emitter does not pass, reported at the keyword
// rather than its call.
pub(crate) fn keyword_argument(keyword: &Keyword) -> Unsupported {
    if keyword.arg.is_some() {
        Unsupported::new("keyword argument", PLANNED)
    } else {
        Unsupported::new("`**` unpacking in a call", UNPLANNED)
    }
}

// Every starred argument, reported at the argument rather than its call.
pub(crate) fn starred_argument() -> Unsupported {
    Unsupported::new("starred argument", PLANNED)
}

// A generator anywhere but where the emitter iterates it, binds it to a
// name, returns it or passes it to the program's own function.
pub(crate) fn misplaced_generator() -> Unsupported {
    misplaced("generator")
}

// An `Iterable` value anywhere a generator could not be.
pub(crate) fn misplaced_iterable() -> Unsupported {
    misplaced("`Iterable` value")
}

fn misplaced(kind: &str) -> Unsupported {
    Unsupported::new(
        format!(
            "{kind} outside a `for` statement, a comprehension, an assignment to a name, a \
             `return`, a `yield from`, an argument of the program's own function, `set()`, \
             `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()`"
        ),
        PLANNED,
    )
}

/// Name an unsupported expression, judged by its syntax alone.
pub(crate) fn expression(expr: &Expr) -> Option<Unsupported> {
    let unsupported = |construct: &str, planned| Some(Unsupported::new(construct, planned));
    match expr {
        Expr::ListComp(ExprListComp { generators, .. })
        | Expr::SetComp(ExprSetComp { generators, .. })
        | Expr::Generator(ExprGenerator { generators, .. })
            if asynchronous(generators) =>
        {
            unsupported("asynchronous comprehension", UNPLANNED)
        }
        Expr::DictComp(comprehension) if asynchronous(&comprehension.generators) => {
            unsupported("asynchronous comprehension", UNPLANNED)
        }
        Expr::DictComp(comprehension) if comprehension.key.is_none() => {
            unsupported("dict unpacking in a comprehension", UNPLANNED)
        }
        Expr::Tuple(ExprTuple { elts, ctx, .. }) | Expr::List(ExprList { elts, ctx, .. })
            if ctx.is_store() =>
        {
            star_unpacking(elts)
        }
        Expr::TString(_) => unsupported("t-string", UNPLANNED),
        Expr::EllipsisLiteral(_) => unsupported("`...` literal", UNPLANNED),
        Expr::Await(_) => unsupported("`await` expression", UNPLANNED),
        Expr::Yield(_) | Expr::YieldFrom(_) => {
            unsupported("value of a `yield` expression", UNPLANNED)
        }
        Expr::Attribute(attr) if !matches!(attr.attr.as_str(), "real" | "imag") => {
            unsupported("attribute access", PLANNED)
        }
        Expr::Call(call) if !matches!(*call.func, Expr::Name(_) | Expr::Attribute(_)) => {
            unsupported(
                "call of an expression other than a name or method",
                UNPLANNED,
            )
        }
        Expr::BinOp(binary) if !translated(binary.op) => {
            unsupported(&format!("`{}` operator", binary.op.as_str()), UNPLANNED)
        }
        Expr::Compare(compare)
            if compare
                .ops
                .iter()
                .zip(compare.operands.windows(2))
                .any(|(op, pair)| {
                    matches!(op, CmpOp::Is | CmpOp::IsNot)
                        && !pair.iter().any(Expr::is_none_literal_expr)
                }) =>
        {
            unsupported(
                "identity comparison with a value other than `None`",
                PLANNED,
            )
        }
        Expr::IpyEscapeCommand(_) => unsupported("IPython escape command", UNPLANNED),
        _ => None,
    }
}

fn star_unpacking(targets: &[Expr]) -> Option<Unsupported> {
    let star = targets.iter().position(Expr::is_starred_expr)?;
    star_counts(star, targets.len() - star - 1)
        .map(|construct| Unsupported::new(construct, UNPLANNED))
}

// CPython's compiler packs the counts of targets around a star into one
// C `int` operand, `before | after << 8`, and raises a `SyntaxError` for
// counts that do not fit.
fn star_counts(before: usize, after: usize) -> Option<&'static str> {
    if before >= 1 << 8 {
        Some("more than 255 targets before a starred target")
    } else if after >= (i32::MAX >> 8) as usize {
        Some("more than 8388606 targets after a starred target")
    } else {
        None
    }
}

fn asynchronous(generators: &[Comprehension]) -> bool {
    generators.iter().any(|generator| generator.is_async)
}

/// Report whether the emitter translates an arithmetic operator.
pub(crate) fn arithmetic(op: Operator) -> bool {
    use Operator::{Add, Div, FloorDiv, Mod, Mult, Pow, Sub};
    matches!(op, Add | Sub | Mult | Div | FloorDiv | Mod | Pow)
}

/// Report whether an expression statement has no effect: a string literal,
/// such as a docstring, or `...`.
pub(crate) fn inert(value: &Expr) -> bool {
    value.is_string_literal_expr() || value.is_ellipsis_literal_expr()
}

// `@` needs a class that defines it.
fn translated(op: Operator) -> bool {
    op != Operator::MatMult
}

// A literal constant evaluates to an equal value every time, so a call can
// fill it in instead of keeping the value Python built at definition time.
pub(crate) fn constant(expr: &Expr) -> bool {
    match expr {
        Expr::NoneLiteral(_)
        | Expr::NumberLiteral(_)
        | Expr::StringLiteral(_)
        | Expr::BytesLiteral(_)
        | Expr::BooleanLiteral(_) => true,
        Expr::UnaryOp(unary) => {
            matches!(unary.op, UnaryOp::USub | UnaryOp::UAdd)
                && matches!(*unary.operand, Expr::NumberLiteral(_))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
