//! Find the top-level statements that cannot call a function.

use ruff_python_ast::{
    AnyParameterRef, Expr, Operator, Stmt, StmtFunctionDef,
    visitor::{self, Visitor},
};

use crate::analysis::{
    self, aliases,
    classes::{Classes, Lookup, Role},
    dataclasses, decorators,
};
use crate::hir::dunder::Dunder;
use crate::program::Program;
use crate::syntax;

pub(crate) fn is_assignment(stmt: &Stmt) -> bool {
    matches!(stmt, Stmt::Assign(_) | Stmt::AnnAssign(_))
}

// Report whether a top-level statement runs no code that can read the
// module's names. An imported module cannot reach this one: the gate
// rejects imports of the entry module and eager import cycles. The emitter
// skips this analysis for every module that participates in a cycle
// through a function.
pub(crate) fn inert(program: &Program, module: usize, stmt: &Stmt) -> bool {
    let model = &program.modules[module].model;
    match stmt {
        _ if aliases::type_name(model, stmt).is_some() => true,
        Stmt::FunctionDef(def) => {
            literal_defaults(def) && !decorators::decorated(program, module, def)
        }
        Stmt::ClassDef(class) => {
            class.arguments.is_none() && class.body.iter().all(|stmt| inert(program, module, stmt))
        }
        Stmt::Pass(_) | Stmt::Import(_) | Stmt::ImportFrom(_) => true,
        Stmt::Expr(s) => syntax::inert(&s.value),
        // Storing in an element or attribute evaluates the target.
        Stmt::Assign(s) => s.targets.iter().all(Expr::is_name_expr) && syntax::constant(&s.value),
        Stmt::AnnAssign(s) => s.value.as_deref().is_none_or(syntax::constant),
        _ => false,
    }
}

// Report whether running a top-level statement cannot call any function.
// An imported module cannot reach this one, for the reasons `inert`
// gives. A def runs its decorators and defaults, and before Python 3.14 its
// annotations and those of annotated assignments, while a subscript target
// can call a function even with a literal value.
// `checked` says that the caller has already checked the decorators of a
// `def`.
pub(crate) fn call_free(
    program: &Program,
    classes: &Classes,
    module: usize,
    stmt: &Stmt,
    checked: bool,
    reads: Reads,
) -> bool {
    let model = &program.modules[module].model;
    let plain_value = |expr: &Expr| CallFree::check(expr, reads);
    match stmt {
        _ if aliases::type_name(model, stmt).is_some() => true,
        Stmt::FunctionDef(def) => {
            (checked
                || decorators::overload(model, def)
                || !decorators::decorated(program, module, def))
                && def
                    .parameters
                    .iter_non_variadic_params()
                    .filter_map(|param| param.default.as_deref())
                    .all(&plain_value)
                && def
                    .parameters
                    .iter()
                    .filter_map(AnyParameterRef::annotation)
                    .chain(def.returns.as_deref())
                    .all(plain_annotation)
        }
        Stmt::ClassDef(class) => {
            let index = classes.defined_by(model, class);
            let hook = classes.lookup_after(index, index, Dunder::InitSubclass.into());
            // A value that the body binds can have `__set_name__`.
            let reads = if classes.names_values() {
                Reads::None
            } else {
                reads
            };
            class.bases().iter().all(plain_annotation)
                && class.keywords().is_empty()
                && classes.metaclass(index).is_none()
                && !matches!(hook, Lookup::Function { .. })
                && class.body.iter().all(|stmt| {
                    let decorated = matches!(stmt, Stmt::FunctionDef(def)
                            if !decorators::overload(model, def)
                                && analysis::classes::role(program, module, def)
                                    == Role::Decorated);
                    !decorated && call_free(program, classes, module, stmt, true, reads)
                })
        }
        Stmt::Pass(_) | Stmt::Import(_) | Stmt::ImportFrom(_) => true,
        Stmt::Expr(s) => plain_value(&s.value),
        Stmt::Assign(s) => s.targets.iter().all(Expr::is_name_expr) && plain_value(&s.value),
        Stmt::AnnAssign(s) => {
            s.target.is_name_expr()
                && plain_annotation(&s.annotation)
                && s.value.as_deref().is_none_or(|value| match value {
                    // `field` only keeps its arguments.
                    Expr::Call(call) if dataclasses::is_field(model, &call.func) => {
                        let mut keywords = call.arguments.keywords.iter();
                        call.arguments.args.is_empty()
                            && keywords.all(|keyword| plain_value(&keyword.value))
                    }
                    value => plain_value(value),
                })
        }
        _ => false,
    }
}

// Report whether a def's defaults hold only literals and displays of them,
// which neither call a function nor read a name.
fn literal_defaults(def: &StmtFunctionDef) -> bool {
    def.parameters
        .iter_non_variadic_params()
        .filter_map(|param| param.default.as_deref())
        .all(literal_display)
}

// Report whether an expression holds only literals and displays of them,
// which build builtin objects without calling any function. Hashing a
// literal set element or dict key runs no user code either.
fn literal_display(expr: &Expr) -> bool {
    CallFree::check(expr, Reads::None)
}

// Report whether an annotation names types with only names, attributes,
// subscripts, `|` unions and literals. Their hooks, such as
// `__class_getitem__` or a metaclass operator, cannot call this module's
// functions: the gate rejects them in the program's classes, so only imported
// classes define them, and an imported module cannot reach this one.
fn plain_annotation(expr: &Expr) -> bool {
    CallFree::check(expr, Reads::Annotation)
}

// What an expression may read besides literals and displays.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reads {
    None,
    // Reading a name raises at worst and calls no function.
    Names,
    Annotation,
}

struct CallFree {
    reads: Reads,
    free: bool,
}

impl CallFree {
    fn check(expr: &Expr, reads: Reads) -> bool {
        let mut visitor = Self { reads, free: true };
        visitor.visit_expr(expr);
        visitor.free
    }
}

impl Visitor<'_> for CallFree {
    fn visit_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::List(_) | Expr::Tuple(_) | Expr::Set(_) | Expr::Dict(_) => {
                visitor::walk_expr(self, expr);
            }
            Expr::Name(_) if self.reads != Reads::None => {}
            Expr::Attribute(_) | Expr::Subscript(_) if self.reads == Reads::Annotation => {
                visitor::walk_expr(self, expr);
            }
            Expr::BinOp(op) if self.reads == Reads::Annotation && op.op == Operator::BitOr => {
                visitor::walk_expr(self, expr);
            }
            _ if syntax::constant(expr) => {}
            Expr::EllipsisLiteral(_) => {}
            _ => self.free = false,
        }
    }
}
