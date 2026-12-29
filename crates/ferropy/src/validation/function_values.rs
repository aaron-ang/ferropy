//! Check functions and lambdas used as values.

use ruff_python_ast::{Expr, ExprLambda, visitor::Visitor};
use ruff_text_size::Ranged;

use ty_python_semantic::types::Type;

use super::Validator;
use crate::{
    analysis::{self, aliases::InferredType},
    program::FunctionRead,
    syntax::Unsupported,
};

impl<'a> Validator<'a, '_> {
    // Report whether an expression defines or names a function that a call can
    // pass as a value: a lambda, a function the program defines, or a builtin
    // function, class or method, which the emitter calls as a call of it does.
    pub(super) fn function_value(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Lambda(_) => true,
            // ty types the generic containers as aliases, not classes.
            Expr::Name(name) if analysis::builtin(self.model, expr, &name.id) => {
                matches!(name.id.as_str(), "list" | "tuple" | "set" | "frozenset")
                    || matches!(
                        expr.inferred_type(self.model),
                        Some(Type::FunctionLiteral(_) | Type::ClassLiteral(_))
                    )
            }
            Expr::Attribute(attr) if analysis::builtin_class(self.model, &attr.value).is_some() => {
                true
            }
            Expr::Name(_) | Expr::Attribute(_)
                if self.program.library_function(self.module, expr).is_some() =>
            {
                true
            }
            _ => {
                matches!(
                    expr.inferred_type(self.model),
                    Some(ty @ Type::FunctionLiteral(_)) if !self.is_async(ty)
                ) && !self.own_method(expr)
                    && self.own_function(expr)
            }
        }
    }

    // Check a function that a call passes as a value.
    pub(super) fn visit_function_value(&mut self, expr: &'a Expr) {
        if expr.is_lambda_expr() || !self.function_value(expr) {
            self.visit_expr(expr);
        }
    }

    // Check a function that a builtin such as `map` or `sorted` takes. The
    // emitter takes no method there, so a method read is rejected.
    pub(super) fn visit_builtin_function(&mut self, expr: &'a Expr) {
        self.builtin_argument = Some(expr.range());
        self.visit_function_value(expr);
        self.builtin_argument = None;
    }

    // Check a name or an attribute that reads a function by the name its
    // `def` binds, and report whether `expr` is one.
    pub(super) fn named_function(&mut self, expr: &Expr) -> bool {
        let named = match expr {
            Expr::Name(name) => name.ctx.is_load(),
            Expr::Attribute(attr) => attr.ctx.is_load(),
            _ => false,
        };
        if !named
            || !matches!(
                expr.inferred_type(self.model),
                Some(Type::FunctionLiteral(_))
            )
            || self.program.function_read(self.module, expr) == FunctionRead::Stored
        {
            return false;
        }
        if !self.function_value(expr) {
            let construct = if expr
                .inferred_type(self.model)
                .is_some_and(|ty| self.is_async(ty))
            {
                "an `async` function as a value"
            } else {
                "a function the program does not define as a value"
            };
            self.unsupported(expr.range(), &Unsupported::new(construct, true));
        }
        true
    }

    // Check a lambda whose parameters take the types ty infers from where
    // it is passed. ty types a variadic parameter's elements, and a
    // parameter that only its default sets, as `Unknown`.
    pub(super) fn visit_lambda(&mut self, lambda: &'a ExprLambda) {
        let mut typed = true;
        if let Some(parameters) = lambda.parameters.as_deref() {
            for parameter in parameters.iter_non_variadic_params() {
                if let Some(default) = &parameter.default {
                    self.visit_expr(default);
                }
            }
            for parameter in parameters {
                let variadic = parameter.is_variadic();
                let parameter = parameter.as_parameter();
                let error = if variadic {
                    self.collection_error(parameter)
                } else {
                    self.type_error_of(parameter.inferred_type(self.model))
                };
                if self.typed
                    && let Some((code, reason)) = error
                {
                    self.add(parameter, code, &reason);
                    typed = false;
                }
            }
        }
        if typed && !simple_parameters(lambda) {
            let construct = "lambda with variadic or keyword-only parameters";
            self.unsupported(lambda.range(), &Unsupported::new(construct, false));
            typed = false;
        }
        if analysis::yields_in(&lambda.body) {
            let construct = "lambda that yields";
            self.unsupported(lambda.range(), &Unsupported::new(construct, false));
            typed = false;
        }
        if typed {
            self.visit_expr(&lambda.body);
        } else {
            self.untyped(|validator| validator.visit_expr(&lambda.body));
        }
    }

    // Reject an object assigned where a `Callable` annotation declares the
    // name, as the emitter has no function that holds an object.
    pub(super) fn callable_assignment(&mut self, annotation: &Expr, value: &Expr) {
        if analysis::callable_annotation(self.model, annotation).is_some()
            && self.is_object_instance(value)
        {
            let construct = "an object where a `Callable` is expected";
            self.unsupported(value.range(), &Unsupported::new(construct, false));
        }
    }
}

// Report whether a lambda takes only positional parameters.
pub(super) fn simple_parameters(lambda: &ExprLambda) -> bool {
    lambda.parameters.as_deref().is_none_or(|parameters| {
        parameters.kwonlyargs.is_empty()
            && parameters.vararg.is_none()
            && parameters.kwarg.is_none()
    })
}
