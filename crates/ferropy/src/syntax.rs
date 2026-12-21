//! Name the Python constructs the emitter never translates, whatever their
//! types, and whether a milestone plans each one.

use ruff_python_ast::{
    CmpOp, Comprehension, Expr, ExprGenerator, ExprListComp, ExprSetComp, Operator, Stmt,
    StmtFunctionDef, UnaryOp,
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
        Stmt::ClassDef(_) => unsupported("class definition", PLANNED),
        Stmt::Try(_) => unsupported("`try` statement", PLANNED),
        Stmt::Raise(_) => unsupported("`raise` statement", PLANNED),
        Stmt::With(_) => unsupported("`with` statement", PLANNED),
        Stmt::Delete(_) => unsupported("`del` statement", PLANNED),
        Stmt::Global(_) => unsupported("`global` statement", UNPLANNED),
        Stmt::Nonlocal(_) => unsupported("`nonlocal` statement", UNPLANNED),
        Stmt::Assert(_) => unsupported("`assert` statement", UNPLANNED),
        Stmt::Match(_) => unsupported("`match` statement", UNPLANNED),
        Stmt::TypeAlias(_) => unsupported("`type` alias", UNPLANNED),
        Stmt::ImportFrom(import) if import.names.iter().any(|alias| &alias.name == "*") => {
            unsupported("`import *`", UNPLANNED)
        }
        // A string literal statement, such as a docstring, has no effect.
        Stmt::Expr(s) if !s.value.is_call_expr() && !s.value.is_string_literal_expr() => {
            unsupported("expression statement other than a call", UNPLANNED)
        }
        Stmt::AugAssign(assign) if matches!(assign.target.as_ref(), Expr::Subscript(sub) if sub.slice.is_slice_expr()) => {
            unsupported("augmented assignment to a slice", UNPLANNED)
        }
        Stmt::AugAssign(assign) if !translated(assign.op) => {
            unsupported(&format!("`{}=` operator", assign.op.as_str()), UNPLANNED)
        }
        Stmt::Assign(assign) if assign.targets.len() > 1 => {
            unsupported("chained assignment", UNPLANNED)
        }
        Stmt::AnnAssign(assign) if assign.value.is_none() => {
            unsupported("annotation without a value", UNPLANNED)
        }
        Stmt::AnnAssign(assign) if !assign.target.is_name_expr() => {
            unsupported("annotated assignment to an item or attribute", UNPLANNED)
        }
        Stmt::For(stmt) if stmt.is_async => unsupported("`async for` loop", UNPLANNED),
        Stmt::For(stmt) if !stmt.orelse.is_empty() => {
            unsupported("`else` clause on a loop", UNPLANNED)
        }
        Stmt::While(stmt) if !stmt.orelse.is_empty() => {
            unsupported("`else` clause on a loop", UNPLANNED)
        }
        Stmt::FunctionDef(def) if def.is_async => unsupported("`async` function", UNPLANNED),
        Stmt::FunctionDef(def) if !def.decorator_list.is_empty() => {
            unsupported("decorator", PLANNED)
        }
        Stmt::FunctionDef(def) => method(def),
        _ => None,
    }
}

/// Name the construct a method's definition uses that the emitter never
/// translates. The class report covers its decorators.
pub(crate) fn method(def: &StmtFunctionDef) -> Option<Unsupported> {
    let unsupported = |construct: &str, planned| Some(Unsupported::new(construct, planned));
    if def.is_async {
        unsupported("`async` function", UNPLANNED)
    } else if def.type_params.is_some() {
        unsupported("type parameter list", UNPLANNED)
    } else if def.parameters.vararg.is_some() || def.parameters.kwarg.is_some() {
        unsupported("`*args` or `**kwargs` parameter", UNPLANNED)
    } else if !def.parameters.kwonlyargs.is_empty() {
        unsupported("keyword-only parameter", PLANNED)
    } else {
        None
    }
}

/// Name an assignment target the emitter cannot store to. Starred and
/// attribute targets are reported as expressions.
pub(crate) fn target(target: &Expr, nested: bool) -> Option<Unsupported> {
    match target {
        Expr::List(_) => Some(Unsupported::new("list unpacking target", UNPLANNED)),
        Expr::Tuple(_) if nested => Some(Unsupported::new("nested unpacking", UNPLANNED)),
        Expr::Tuple(tuple) => tuple.elts.iter().find_map(|elt| self::target(elt, true)),
        _ => None,
    }
}

// Every keyword argument, reported at the keyword rather than its call.
pub(crate) fn keyword_argument() -> Unsupported {
    Unsupported::new("keyword argument", PLANNED)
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
        Expr::Lambda(_) => unsupported("lambda", PLANNED),
        Expr::Starred(_) => unsupported("starred unpacking", PLANNED),
        Expr::Dict(dict) if dict.items.iter().any(|item| item.key.is_none()) => {
            unsupported("dict unpacking", UNPLANNED)
        }
        Expr::TString(_) => unsupported("t-string", UNPLANNED),
        Expr::BytesLiteral(_) => unsupported("bytes literal", UNPLANNED),
        Expr::EllipsisLiteral(_) => unsupported("`...` literal", UNPLANNED),
        Expr::Named(_) => unsupported("assignment expression", UNPLANNED),
        Expr::Await(_) => unsupported("`await` expression", UNPLANNED),
        Expr::Yield(_) | Expr::YieldFrom(_) => unsupported("`yield` expression", UNPLANNED),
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
        Expr::UnaryOp(unary) if unary.op == UnaryOp::Invert => {
            unsupported("`~` operator", UNPLANNED)
        }
        Expr::Compare(compare) if compare.ops.len() > 1 => {
            unsupported("chained comparison", UNPLANNED)
        }
        Expr::Compare(compare)
            if matches!(compare.ops[0], CmpOp::Is | CmpOp::IsNot)
                && !compare.operands.iter().any(Expr::is_none_literal_expr) =>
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

fn asynchronous(generators: &[Comprehension]) -> bool {
    generators.iter().any(|generator| generator.is_async)
}

/// Report whether the emitter translates an arithmetic operator.
pub(crate) fn arithmetic(op: Operator) -> bool {
    use Operator::{Add, Div, FloorDiv, Mod, Mult, Sub};
    matches!(op, Add | Sub | Mult | Div | FloorDiv | Mod)
}

// The bitwise operators `|`, `&` and `^` translate between sets only, which
// takes types to decide.
fn translated(op: Operator) -> bool {
    use Operator::{BitAnd, BitOr, BitXor};
    arithmetic(op) || matches!(op, BitOr | BitAnd | BitXor)
}

// A literal constant evaluates to an equal value every time, so a call can
// fill it in instead of keeping the value Python built at definition time.
pub(crate) fn constant(expr: &Expr) -> bool {
    match expr {
        Expr::NoneLiteral(_)
        | Expr::NumberLiteral(_)
        | Expr::StringLiteral(_)
        | Expr::BooleanLiteral(_) => true,
        Expr::UnaryOp(unary) => {
            matches!(unary.op, UnaryOp::USub | UnaryOp::UAdd)
                && matches!(*unary.operand, Expr::NumberLiteral(_))
        }
        _ => false,
    }
}
