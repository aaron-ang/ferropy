//! Code whose type or reachability ty decides from the value of a literal.
//! An expression typed with a literal value that it no longer holds makes
//! such code wrong.

use ruff_python_ast::{
    Comprehension, ElifElseClause, Expr, ExprGenerator, Operator, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{
    SemanticModel,
    types::{Type, ide_support, ide_support::UnreachableKind},
};

use crate::analysis::aliases::InferredType;

/// The expressions whose literal value ty may use: indices, exponents and
/// tests.
pub(crate) struct Uses<'m, 'db> {
    model: &'m SemanticModel<'db>,
    ranges: Vec<TextRange>,
    // Whether one of them takes its value from a variable or a call.
    inferred: bool,
}

impl<'m, 'db> Uses<'m, 'db> {
    pub(crate) fn in_body(model: &'m SemanticModel<'db>, body: &[Stmt]) -> Self {
        let mut uses = Self::new(model);
        uses.visit_body(body);
        uses
    }

    pub(crate) fn in_generator(model: &'m SemanticModel<'db>, generator: &ExprGenerator) -> Self {
        let mut uses = Self::new(model);
        uses.visit_expr(&generator.elt);
        for clause in &generator.generators {
            uses.visit_comprehension(clause);
        }
        uses
    }

    fn new(model: &'m SemanticModel<'db>) -> Self {
        Self {
            model,
            ranges: Vec::new(),
            inferred: false,
        }
    }

    pub(crate) fn contains(&self, range: TextRange) -> bool {
        self.ranges.iter().any(|used| used.contains_range(range))
    }

    /// Report whether ty decides any code of the module from a literal value
    /// that a variable or a call has.
    pub(crate) fn decide(&self) -> bool {
        self.inferred
            || ide_support::unreachable_ranges(self.model.db(), self.model.program_file())
                .iter()
                .any(|unreachable| unreachable.kind == UnreachableKind::CurrentAnalysis)
    }

    fn add(&mut self, expr: &Expr) {
        self.ranges.push(expr.range());
        let mut values = Values {
            model: self.model,
            literal: false,
        };
        values.visit_expr(expr);
        self.inferred |= values.literal;
    }

    // ty decides a test only when the whole test has a literal value.
    fn add_test(&mut self, test: &Expr) {
        if is_literal(self.model, test) {
            self.add(test);
        }
    }
}

impl<'a> Visitor<'a> for Uses<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::If(stmt) => self.add_test(&stmt.test),
            Stmt::While(stmt) => self.add_test(&stmt.test),
            Stmt::Assert(stmt) => self.add_test(&stmt.test),
            Stmt::Match(stmt) => self.add_test(&stmt.subject),
            Stmt::AugAssign(stmt) if stmt.op == Operator::Pow => self.add(&stmt.value),
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_elif_else_clause(&mut self, clause: &'a ElifElseClause) {
        if let Some(test) = &clause.test {
            self.add_test(test);
        }
        visitor::walk_elif_else_clause(self, clause);
    }

    fn visit_comprehension(&mut self, clause: &'a Comprehension) {
        for test in &clause.ifs {
            self.add_test(test);
        }
        visitor::walk_comprehension(self, clause);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Subscript(subscript) => self.add(&subscript.slice),
            Expr::BinOp(binary) if binary.op == Operator::Pow => self.add(&binary.right),
            Expr::If(conditional) => self.add_test(&conditional.test),
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}

// Whether a variable or a call within an expression has a literal value.
struct Values<'m, 'db> {
    model: &'m SemanticModel<'db>,
    literal: bool,
}

impl<'a> Visitor<'a> for Values<'_, '_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        self.literal |= matches!(
            expr,
            Expr::Name(_) | Expr::Call(_) | Expr::Attribute(_) | Expr::Subscript(_)
        ) && is_literal(self.model, expr);
        visitor::walk_expr(self, expr);
    }
}

fn is_literal(model: &SemanticModel, expr: &Expr) -> bool {
    expr.inferred_type(model).is_some_and(|ty| match ty {
        Type::LiteralValue(_) => true,
        Type::Union(union) => union
            .elements(model.db())
            .iter()
            .any(|element| matches!(element, Type::LiteralValue(_))),
        _ => false,
    })
}
