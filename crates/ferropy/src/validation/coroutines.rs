//! Check `async` functions and the coroutines that their calls make.

use ruff_python_ast::{Expr, ExprCall, StmtFunctionDef, visitor::Visitor};
use ruff_text_size::Ranged;
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::types::Type;

use super::Validator;
use crate::{
    analysis::{self, aliases::InferredType, dunder::Dunder},
    rust_type::RustType,
    syntax::{self, Unsupported},
};

impl<'a> Validator<'a, '_> {
    // Check what an `async` function is and what any function returns.
    pub(super) fn check_async(&mut self, def: &StmtFunctionDef) {
        if def.is_async && analysis::yields(def) {
            let construct = "asynchronous generator";
            self.unsupported(def.name.range(), &Unsupported::new(construct, true));
        }
        let Some(returns) = def.returns.as_deref() else {
            return;
        };
        let construct = match self.representation(returns) {
            Some(RustType::Coroutine) => "function that returns a coroutine",
            Some(RustType::Generator | RustType::Iterable) if def.is_async => {
                "`async` function that returns a generator or an `Iterable`"
            }
            _ => return,
        };
        self.unsupported(returns.range(), &Unsupported::new(construct, true));
    }

    fn representation(&self, expr: &Expr) -> Option<RustType> {
        self.rust_type(expr.inferred_type(self.model)?).ok()
    }

    // Reject a coroutine that nothing around `expr` runs.
    pub(super) fn check_coroutine(&mut self, expr: &Expr) {
        if !self.driven.contains(&expr.range())
            && !expr.is_await_expr()
            && self.representation(expr) == Some(RustType::Coroutine)
        {
            self.unsupported(expr.range(), &syntax::misplaced_coroutine());
        }
    }

    // Check the operand of an `await`.
    pub(super) fn visit_awaited(&mut self, value: &'a Expr) {
        if !self.makes_coroutine(value) && !self.awaitable(value) {
            let construct = "`await` of anything but an object with an `__await__` or a call of an `async` function of the program";
            self.unsupported(value.range(), &Unsupported::new(construct, true));
        }
        self.driven.insert(value.range());
        self.visit_expr(value);
    }

    // Report whether every object that `value` may be has an `__await__`.
    fn awaitable(&self, value: &Expr) -> bool {
        let classes = Self::object_classes(self.representation(value));
        let defines = |&class: &usize| self.classes.defined(class, Dunder::Await).is_some();
        !classes.is_empty() && classes.iter().all(defines)
    }

    // Check a statement that calls a method of a new coroutine, and report
    // whether `call` is one. ty gives what the coroutine yields no type, so only
    // a statement, which drops that value, can call `send` or `throw`.
    pub(super) fn visit_driven(&mut self, call: &'a ExprCall) -> bool {
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return false;
        };
        if !self.makes_coroutine(&attr.value)
            || !matches!(attr.attr.as_str(), "send" | "throw" | "close")
            || self.ty_errors.contains(&attr.range())
        {
            return false;
        }
        self.driven.insert(attr.value.range());
        self.visit_expr(&attr.value);
        let arguments = &call.arguments;
        for argument in arguments.args.iter().filter(|arg| arg.is_starred_expr()) {
            self.unsupported(argument.range(), &syntax::starred_argument());
        }
        if attr.attr.as_str() == "throw" {
            self.visit_thrown(call);
        } else {
            for argument in &arguments.args {
                self.visit_expr(argument);
            }
        }
        for keyword in &arguments.keywords {
            self.visit_keyword(keyword);
        }
        true
    }

    // Report whether `expr` calls an `async` function of the program by name.
    fn makes_coroutine(&self, expr: &Expr) -> bool {
        matches!(expr, Expr::Call(call) if self.own_function(&call.func))
            && self.representation(expr) == Some(RustType::Coroutine)
    }

    // Report whether `ty` is an `async` function.
    pub(super) fn is_async(&self, ty: Type) -> bool {
        let db = self.model.db();
        ty.definition(db, &self.environment)
            .and_then(|found| found.definition())
            .is_some_and(|definition| {
                let DefinitionKind::Function(def) = definition.kind(db) else {
                    return false;
                };
                let module = self.program.module_index(definition.file(db));
                module.is_some_and(|module| def.node(&self.program.modules[module].parsed).is_async)
            })
    }
}
