//! Check `async` functions and the coroutines that their calls make.

use ruff_python_ast::{Expr, ExprAwait, ExprCall, StmtFunctionDef, visitor::Visitor};
use ruff_text_size::Ranged;
use ty_python_semantic::types::Type;

use super::Validator;
use crate::{
    analysis::{aliases::InferredType, asynchronous, dunder::Dunder},
    library::Operation,
    rust_type::{self, RustType},
    syntax::{self, Unsupported},
};

impl<'a> Validator<'a, '_> {
    // Check what an `async` function is and what any function returns.
    pub(super) fn check_async(&mut self, def: &StmtFunctionDef) {
        let Some(returns) = def.returns.as_deref() else {
            return;
        };
        if def.is_async
            && let Some(RustType::Generator | RustType::Iterable) = self.representation(returns)
        {
            let construct = "`async` function that returns a generator or an `Iterable`";
            self.unsupported(returns.range(), &Unsupported::new(construct, true));
        }
    }

    fn representation(&self, expr: &Expr) -> Option<RustType> {
        self.rust_type(expr.inferred_type(self.model)?).ok()
    }

    // Check `expr`, which is the `await` in `awaited`.
    pub(super) fn visit_awaited(&mut self, expr: &'a Expr, awaited: &'a ExprAwait) {
        let value = &awaited.value;
        let ty = value.inferred_type(self.model);
        let parts = ty.map(|ty| rust_type::elements(self.model.db(), ty));
        if !parts.is_some_and(|parts| parts.into_iter().all(|part| self.awaitable(part))) {
            let construct = "`await` of anything but a coroutine, an `Awaitable` or an object with an `__await__`";
            self.unsupported(value.range(), &Unsupported::new(construct, true));
        } else if self.representation(expr) == Some(RustType::Generator) {
            let construct = "`await` whose result is a generator";
            self.unsupported(value.range(), &Unsupported::new(construct, true));
        }
        if let Expr::Call(call) = value.as_ref()
            && self.asyncio(&call.func) == Some(Operation::Gather)
        {
            if self.representation(expr) == Some(RustType::Tuple)
                && !self.unpacked.contains(&expr.range())
            {
                let construct = "result of `asyncio.gather` that is not unpacked at once by an assignment or a `for`";
                self.unsupported(value.range(), &Unsupported::new(construct, true));
            }
            self.visit_callee(&call.func);
            self.visit_call_arguments(call, false);
        } else if let Expr::Call(call) = value.as_ref()
            && let Some(operation) = asynchronous::operation(self.model, &self.environment, call)
        {
            self.visit_operation(call, &operation);
        } else {
            self.visit_expr(value);
        }
    }

    // Check the parts of `call`, which advances or ends an asynchronous
    // iterator.
    fn visit_operation(&mut self, call: &'a ExprCall, operation: &asynchronous::Operation<'a>) {
        self.visit_expr(operation.iterator);
        let starred = operation
            .arguments
            .iter()
            .filter(|arg| arg.is_starred_expr());
        for argument in starred {
            self.unsupported(argument.range(), &syntax::starred_argument());
        }
        if operation.kind == asynchronous::Kind::Throw {
            self.visit_thrown(call);
        } else {
            for argument in operation.arguments {
                self.visit_expr(argument);
            }
        }
        for keyword in &call.arguments.keywords {
            self.visit_keyword(keyword);
        }
    }

    // Reject `call` if its result needs an `await` at once and has none.
    pub(super) fn check_operation(&mut self, call: &ExprCall) {
        if asynchronous::operation(self.model, &self.environment, call).is_some() {
            let construct =
                "call of `anext` or of a method of an asynchronous generator outside an `await`";
            self.unsupported(call.range(), &Unsupported::new(construct, true));
        } else if self.gathers_tuple(call) {
            let construct =
                "call of `asyncio.gather` with a fixed number of awaitables outside an `await`";
            self.unsupported(call.range(), &Unsupported::new(construct, true));
        }
    }

    // The operation of `asyncio` that `callee` names, if it names one.
    pub(super) fn asyncio(&self, callee: &Expr) -> Option<Operation> {
        self.program
            .library_function(self.module, callee)?
            .operation
    }

    // Report whether ty can give the result of `call`, a call of
    // `asyncio.gather`, as a tuple, since it knows how many awaitables there
    // are. CPython gives a list.
    fn gathers_tuple(&self, call: &ExprCall) -> bool {
        let counted = |argument: &Expr| match argument {
            Expr::Starred(starred) => {
                matches!(*starred.value, Expr::List(_) | Expr::Set(_))
                    || self.representation(&starred.value) == Some(RustType::Tuple)
            }
            _ => true,
        };
        let awaitables = &call.arguments.args;
        self.asyncio(&call.func) == Some(Operation::Gather)
            && !awaitables.is_empty()
            && awaitables.iter().all(counted)
    }

    // Report whether a value of type `ty` is a coroutine, an `Awaitable` or an
    // object whose every class has an `__await__`.
    fn awaitable(&self, ty: Type) -> bool {
        let db = self.model.db();
        if rust_type::awaitable(db, &self.environment, ty).is_some() {
            return true;
        }
        let classes = Self::object_classes(self.rust_type(ty).ok());
        let defines = |&class: &usize| self.classes.defined(class, Dunder::Await).is_some();
        !classes.is_empty() && classes.iter().all(defines)
    }

    // Check a statement that calls a method of a coroutine, and report whether
    // `call` is one. ty gives what a coroutine yields no type unless an
    // annotation does, but such a statement drops that value.
    pub(super) fn visit_driven(&mut self, call: &'a ExprCall) -> bool {
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return false;
        };
        if self.receiver(attr) != Some(RustType::Coroutine)
            || self.generator_method(&call.func).is_none()
        {
            return false;
        }
        self.visit_expr(&attr.value);
        let arguments = &call.arguments;
        for argument in arguments.args.iter().filter(|arg| arg.is_starred_expr()) {
            self.unsupported(argument.range(), &syntax::starred_argument());
        }
        if self.throws(call) {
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
}
