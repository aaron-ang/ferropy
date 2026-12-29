//! Check generators and the variables that hold them.

use std::mem;

use ruff_python_ast::{
    Expr, ExprGenerator, ExprName,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;

use super::Validator;
use crate::{
    analysis::{self, aliases::InferredType, closure, literals::Uses},
    rust_type::RustType,
    syntax::{self, Unsupported},
};

impl<'a> Validator<'a, '_> {
    // Check an expression whose value is a generator or an `Iterable`,
    // which only a holder can take, and report whether it is a generator
    // expression, whose parts this visits.
    pub(super) fn generator(&mut self, expr: &'a Expr) -> bool {
        let literal = expr.is_generator_expr();
        let read = match expr {
            Expr::Name(name) => name.ctx.is_load(),
            Expr::Attribute(attribute) => attribute.ctx.is_load(),
            Expr::Subscript(subscript) => subscript.ctx.is_load(),
            Expr::Starred(starred) => starred.ctx.is_load(),
            _ => true,
        };
        let handle = if literal {
            Some(RustType::Generator)
        } else {
            read.then(|| self.handle(expr)).flatten()
        };
        let Some(handle) = handle else {
            return false;
        };
        if !self.holders.contains(&expr.range()) {
            if handle == RustType::Iterable {
                self.unsupported(expr.range(), &syntax::misplaced_iterable());
            } else if !literal || !self.check_syntax(expr) {
                self.unsupported(expr.range(), &syntax::misplaced_generator());
            }
            if literal {
                visitor::walk_expr(self, expr);
            }
            return literal;
        }
        if let Expr::Generator(generator) = expr {
            if !self.check_syntax(expr) {
                self.check_shared(generator);
            }
            // The generator can run after the clause ends, which unbinds the
            // exception.
            let clauses = mem::take(&mut self.clauses);
            self.visit_consumed(expr, generator);
            self.clauses = clauses;
        }
        literal
    }

    // ty types the code of a generator expression with the values the
    // variables it reads hold when the scope creates it, though a variable
    // the scope shares with it may change before it runs.
    // Accept a shared variable only where each value the scope can bind
    // has ty's type, up to the literal value of a scalar, which only a
    // subscript or code that ty proves never runs could depend on.
    // TODO: Delete this check once ty types those reads with every value
    // (astral-sh/ty#4876).
    fn check_shared(&mut self, generator: &ExprGenerator) {
        let shared = closure::shared(self.model, self.parsed, generator);
        let pruned = !shared.is_empty() && analysis::prunes(self.model, generator.range());
        let uses = Uses::in_generator(self.model, generator);
        for variable in &shared {
            for read in &variable.reads {
                if read.inferred_type(self.model).is_none() {
                    continue;
                }
                let Some(exact) = self.fits(read, &variable.bindings) else {
                    self.reject_shared(read);
                    break;
                };
                if !exact && (pruned || uses.contains(read.range())) {
                    self.reject_shared(read);
                    break;
                }
            }
        }
    }

    fn reject_shared(&mut self, read: &ExprName) {
        let construct = format!(
            "generator expression that reads `{}`, which may hold another type when the generator runs",
            read.id
        );
        self.unsupported(read.range(), &Unsupported::new(construct, true));
    }

    // Visit an assigned value. A generator may be assigned to a variable,
    // but not unpacked or assigned to several targets.
    pub(super) fn visit_assigned(&mut self, targets: &[Expr], value: &'a Expr) {
        if let [Expr::Name(target)] = targets {
            self.holders.insert(value.range());
            self.check_generator_binding(target, value);
        }
        for target in targets {
            self.check_unpacking(target, value);
        }
        if let [Expr::Tuple(_) | Expr::List(_)] = targets {
            self.visit_iterated(value);
        } else {
            self.visit_expr(value);
        }
    }

    // A variable's storage holds a generator or an `Iterable` only if every
    // value bound to the variable is one of them, since no tagged value holds
    // either. Functions can also bind it through `global` and `nonlocal`.
    fn check_generator_binding(&mut self, target: &ExprName, value: &Expr) {
        let Some(handle) = self.handle(value) else {
            return;
        };
        let own = [target.range()];
        let targets = self.rebound[self.module]
            .find(self.model, target)
            .map_or(&own[..], |(_, bindings)| bindings);
        let mixed = targets
            .iter()
            .flat_map(|&target| closure::binding_values(self.model, self.parsed, target))
            .any(|value| value.and_then(|value| self.handle(value)).is_none());
        if mixed {
            let kind = if handle == RustType::Iterable {
                "an `Iterable` value"
            } else {
                "a generator"
            };
            let construct = format!(
                "variable `{}` that holds {kind} and another value",
                target.id
            );
            self.unsupported(target.range(), &Unsupported::new(construct, false));
        }
    }

    // The representation of a generator or an `Iterable`, which only
    // holders take.
    pub(super) fn handle(&self, expr: &Expr) -> Option<RustType> {
        let ty = expr.inferred_type(self.model)?;
        self.rust_type(ty)
            .ok()
            .filter(|ty| matches!(ty, RustType::Generator | RustType::Iterable))
    }

    // Check a returned value, which a function that returns an `Iterable`
    // may give as a `range` or a dict view.
    pub(super) fn visit_returned(&mut self, value: &'a Expr) {
        if !value.is_none_literal_expr()
            && let Some((def, _)) = self.enclosing.last()
            && analysis::yields(def)
        {
            let construct = "returning a value from a function that yields";
            self.unsupported(value.range(), &Unsupported::new(construct, false));
        }
        self.holders.insert(value.range());
        let returns = self
            .enclosing
            .last()
            .and_then(|(def, _)| def.returns.as_deref());
        let iterable =
            returns.is_some_and(|returns| self.handle(returns) == Some(RustType::Iterable));
        if self.defers() {
            if analysis::builtin(self.model, value, "NotImplemented") {
                return;
            }
            if let Some(function) = analysis::classes::overridden(self.model, value) {
                self.deferred.insert(function.range());
            }
        }
        if !(iterable && self.visit_iterable_source(value)) {
            self.visit_expr(value);
        }
    }
}
