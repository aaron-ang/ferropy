//! Check loops and the other code that iterates a value.

use ruff_python_ast::{
    Expr, ExprCall, ExprContext, ExprGenerator, ExprIf, StmtFor, StmtIf, UnaryOp, visitor::Visitor,
};
use ruff_text_size::Ranged;
use ty_python_semantic::types::Type;

use super::{Validator, names};
use crate::codegen::containers;
use crate::{
    analysis::{
        self,
        aliases::InferredType,
        closure,
        dunder::Dunder,
        iterables::{self, Form},
        named, operators,
    },
    library::Conversion,
    rust_type::{self, RustType},
    syntax::Unsupported,
};

impl<'a> Validator<'a, '_> {
    // Report whether a concrete class iterates through the legacy sequence
    // protocol: it has no `__iter__`, defines `__getitem__`, and its
    // `__getitem__` accepts an `int` index and has a known return type.
    pub(super) fn iterates_by_index(&self, concrete: usize) -> bool {
        if self.classes.defined(concrete, Dunder::Iter).is_some() {
            return false;
        }
        let Some(method) = self.special_method(concrete, Dunder::GetItem) else {
            return false;
        };
        let accepts_int = self
            .parameter_type(method, 1)
            .is_some_and(|param| operators::accepts(param, RustType::Int));
        accepts_int && self.return_type(method).is_some()
    }

    // Reject iterating an object whose class, or a subclass, has neither
    // `__iter__` nor a `__getitem__` that accepts `int`, also as a member of a
    // union.
    pub(super) fn check_iterated(&mut self, iterable: &Expr) {
        let Some(ty) = iterable.inferred_type(self.model) else {
            return;
        };
        let lacking = rust_type::elements(self.model.db(), ty)
            .into_iter()
            .filter_map(|member| match self.rust_type(member) {
                Ok(RustType::Object(class)) => Some(class.index),
                _ => None,
            })
            .flat_map(|class| self.program.classes.family(class))
            .any(|class| {
                self.classes.defined(class, Dunder::Iter).is_none()
                    && !self.iterates_by_index(class)
            });
        if lacking {
            self.unsupported(
                iterable.range(),
                &Unsupported::new("iterating over an object", false),
            );
        }
    }

    pub(super) fn visit_iteration(&mut self, iter: &'a Expr, target: &'a Expr) {
        self.check_iterated(iter);
        self.check_iterated_unpacking(target, iter);
        let mut value = iter;
        match self.form(iter) {
            Form::Generator(generator) => {
                self.visit_consumed(iter, generator);
                value = &generator.elt;
            }
            Form::Range(call) => {
                self.check_syntax(iter);
                self.visit_call_arguments(call, false);
                // ty reports that an `int` does not unpack, which covers the names.
                if target.is_tuple_expr() || target.is_list_expr() {
                    self.taint(target);
                    self.visit_expr(target);
                    return;
                }
                // Nothing checks the type of the `range`, which has no
                // representation, so the target reports its own type.
                self.visit_target(target, None);
                return;
            }
            Form::View(dict, _) => {
                // Nothing checks the view, so the target is checked against the
                // dict and reports its own type.
                self.visit_expr(dict);
                value = dict;
            }
            Form::Members(class) => self.visit_enumeration(class),
            Form::Value => {
                self.holders.insert(iter.range());
                self.visit_expr(iter);
            }
        }
        self.visit_iterated_target(target, value);
    }

    // Check the iterable and the target of an `async for` clause. ty checks that
    // the static type of an object has an `__aiter__`.
    pub(super) fn visit_async_iteration(&mut self, iter: &'a Expr, target: &'a Expr) {
        let db = self.model.db();
        let ty = iter.inferred_type(self.model);
        let parts = ty.map(|ty| rust_type::elements(db, ty));
        if !parts.is_some_and(|parts| parts.into_iter().all(|part| self.async_iterable(part))) {
            let construct =
                "`async for` over anything but an `AsyncIterator` or an object with an `__aiter__`";
            self.unsupported(iter.range(), &Unsupported::new(construct, true));
        }
        self.check_awaited_unpacking(target, iter);
        self.holders.insert(iter.range());
        self.visit_expr(iter);
        self.visit_iterated_target(target, iter);
    }

    // Report whether a value of type `ty` is an asynchronous iterator, or an
    // object whose every class has an `__aiter__`.
    fn async_iterable(&self, ty: Type) -> bool {
        if rust_type::async_iterable(self.model.db(), &self.environment, ty).is_some() {
            return true;
        }
        let classes = Self::object_classes(self.rust_type(ty).ok());
        let mut family = classes
            .iter()
            .flat_map(|&class| self.program.classes.family(class));
        !classes.is_empty() && family.all(|class| self.defines_async_iterator(class))
    }

    fn defines_async_iterator(&self, class: usize) -> bool {
        self.classes.defined(class, Dunder::AIter).is_some()
    }

    // Visit an iterable that its consumer iterates where it is written, such as
    // the one that `sorted` orders. A `range`, a dict view or a generator
    // expression has no value of its type there.
    pub(super) fn visit_iterated(&mut self, iterable: &'a Expr) {
        self.check_iterated(iterable);
        self.visit_iterated_source(iterable);
    }

    fn visit_iterated_source(&mut self, iterable: &'a Expr) {
        if let Expr::Generator(generator) = iterable {
            self.visit_consumed(iterable, generator);
        } else if !self.visit_iterable_source(iterable) {
            self.holders.insert(iterable.range());
            self.visit_expr(iterable);
        }
    }

    // Visit the operand that `in` searches. An `Iterable` can hold a value with a
    // `__contains__`, which its representation does not keep.
    pub(super) fn visit_haystack(&mut self, haystack: &'a Expr) {
        if self.operand_type(haystack) == Some(RustType::Iterable) {
            self.visit_expr(haystack);
        } else {
            self.visit_iterated_source(haystack);
        }
    }

    fn form<'e>(&self, iterable: &'e Expr) -> Form<'e> {
        iterables::form(
            self.model,
            iterable,
            |value| {
                value
                    .inferred_type(self.model)
                    .is_some_and(|ty| self.rust_type(ty) == Ok(RustType::Dict))
            },
            |value| self.enumeration(value).is_some(),
        )
    }

    // Visit a generator expression that its consumer iterates where it is
    // written, so the generator itself needs no type.
    pub(super) fn visit_consumed(&mut self, expr: &'a Expr, generator: &'a ExprGenerator) {
        if !self.check_syntax(expr) {
            for comprehension in &generator.generators {
                self.visit_comprehension(comprehension);
            }
            self.visit_expr(&generator.elt);
        }
    }

    // A generator expression in a clause of a `for` statement's generator
    // yields while the body runs, from copies of the variables it reads.
    // Report one that reads a variable the loop rebinds.
    pub(super) fn check_rebound_reads(&mut self, stmt: &'a StmtFor) {
        let Expr::Generator(generator) = stmt.iter.as_ref() else {
            return;
        };
        let mut rebound = names(&stmt.target, ExprContext::Store);
        rebound.extend(stmt.body.iter().flat_map(analysis::stored_names));
        for clause in &generator.generators {
            if !clause.iter.is_generator_expr() {
                continue;
            }
            let own = names(&clause.iter, ExprContext::Store);
            let reads = names(&clause.iter, ExprContext::Load);
            if reads
                .iter()
                .any(|name| !own.contains(name) && rebound.contains(name))
            {
                let unsupported = Unsupported::new(
                    "generator expression in a `for` statement's generator that reads a variable the loop assigns",
                    true,
                );
                self.unsupported(clause.iter.range(), &unsupported);
            }
        }
    }

    // A call that consumes a generator expression copies the variables that it
    // reads before the call evaluates the arguments after it. Report one that
    // reads a variable which a later argument assigns.
    pub(super) fn check_later_assignments(&mut self, call: &'a ExprCall, index: usize) {
        let Expr::Generator(generator) = &call.arguments.args[index] else {
            return;
        };
        let assigned: Vec<_> = call
            .arguments
            .iter_source_order()
            .filter(|argument| argument.start() > generator.start())
            .flat_map(|argument| named::targets(argument.value()))
            .map(|target| &target.id)
            .collect();
        if assigned.is_empty() {
            return;
        }
        for read in closure::generator_reads(self.model, self.parsed, generator) {
            if assigned.contains(&&read.id) {
                let construct = format!(
                    "generator expression that reads `{}`, which a later argument assigns",
                    read.id
                );
                self.unsupported(read.range(), &Unsupported::new(construct, true));
            }
        }
    }

    // Report whether a call iterates the positional argument at `index` where
    // it is written. `sum` iterates its first argument only, because its start
    // is not an iterable.
    pub(super) fn consumes_argument(&self, call: &ExprCall, index: usize) -> bool {
        if analysis::builtin(self.model, &call.func, "sum")
            || containers::dict_class_method(self.model, &call.func)
        {
            return index == 0;
        }
        if let Some(function) = self.program.library_function(self.module, &call.func) {
            return function.position(index).is_some_and(|index| {
                function.parameters[index].conversion == Conversion::Iterable
            });
        }
        self.consumes_arguments(call)
    }

    // Report whether a call takes keyword arguments that name any key, which
    // are the arguments of `dict` and of `dict.update`.
    pub(super) fn takes_keywords(&self, call: &ExprCall) -> bool {
        analysis::builtin(self.model, &call.func, "dict")
            || matches!(call.func.as_ref(), Expr::Attribute(attr)
                if attr.attr.as_str() == "update" && self.receiver(attr) == Some(RustType::Dict))
    }

    // Report whether a call iterates each positional argument where it is
    // written: `set`, `frozenset`, `dict`, `list`, `tuple`, `any`, `all`, a set
    // method that takes iterables, `list.extend`, `dict.update`, or
    // `dict.fromkeys`.
    pub(super) fn consumes_arguments(&self, call: &ExprCall) -> bool {
        if !call.arguments.keywords.is_empty() && !self.takes_keywords(call) {
            return false;
        }
        if [
            "set",
            "frozenset",
            "dict",
            "list",
            "tuple",
            "any",
            "all",
            "bytes",
        ]
        .iter()
        .any(|name| analysis::builtin(self.model, &call.func, name))
        {
            return true;
        }
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return false;
        };
        let receiver = self.receiver(attr);
        if attr.attr.as_str() == "join" {
            return matches!(receiver, Some(RustType::Bytes | RustType::String));
        }
        let consumer = matches!(
            attr.attr.as_str(),
            "union"
                | "intersection"
                | "difference"
                | "symmetric_difference"
                | "issubset"
                | "issuperset"
                | "isdisjoint"
                | "update"
                | "intersection_update"
                | "difference_update"
                | "symmetric_difference_update"
        );
        let list_extend = attr.attr.as_str() == "extend" && receiver == Some(RustType::List);
        let dict_update = attr.attr.as_str() == "update" && receiver == Some(RustType::Dict);
        let dict_fromkeys = containers::dict_class_method(self.model, &call.func);
        list_extend
            || dict_update
            || dict_fromkeys
            || consumer && receiver.is_some_and(RustType::is_set)
    }

    // Check a value whose entries `dict`, `dict.update` or `|=` adds to a dict,
    // or `**` passes to a call.
    // An object with a `keys` method is a mapping, and any other gives pairs.
    // The emitter picks one of the two for the type of the value.
    pub(super) fn check_entries(&mut self, value: &Expr) {
        let ty = self.operand_type(value);
        let construct = match ty {
            Some(RustType::Object(_) | RustType::Union(_)) => {
                let receivers = ty.and_then(RustType::receivers);
                let classes = receivers.map(|found| self.program.classes.concrete(found));
                let mut mappings = classes
                    .into_iter()
                    .flatten()
                    .map(|class| self.classes.mapping(class));
                let first = mappings.next().flatten();
                if first.is_some() && mappings.all(|mapping| mapping == first) {
                    return;
                }
                "reading entries from an object whose class or subclass sets `keys` in another way"
            }
            Some(RustType::Value | RustType::Iterable) => {
                let pairs = (0..self.classes.entries.len())
                    .all(|class| self.classes.mapping(class) == Some(false));
                if pairs {
                    return;
                }
                "reading entries from a value that can be an object with `keys`"
            }
            _ => return,
        };
        self.unsupported(value.range(), &Unsupported::new(construct, false));
    }

    pub(super) fn iterable_source(&self, value: &Expr) -> bool {
        matches!(
            self.form(value),
            Form::Range(_) | Form::View(..) | Form::Members(_)
        )
    }

    // Visit the argument of a `len` or `bool` call, and report whether `call` is
    // one.
    pub(super) fn visit_measurement(&mut self, call: &ExprCall, value: &'a Expr) -> bool {
        let measured = ["len", "bool"]
            .iter()
            .any(|name| analysis::builtin(self.model, &call.func, name));
        if measured {
            self.visit_measured(value);
        }
        measured
    }

    // Visit an expression whose length or truth the code takes, which a `range`
    // and a dict view have without a representation.
    pub(super) fn visit_measured(&mut self, value: &'a Expr) {
        if !self.visit_iterable_source(value) {
            self.visit_expr(value);
        }
    }

    // Visit an expression that decides a branch. `and` and `or` then test each
    // operand, and make no value.
    pub(super) fn visit_tested(&mut self, value: &'a Expr) {
        if analysis::unreachable(self.model, value.range()) {
            return;
        }
        match value {
            Expr::BoolOp(boolean) => {
                for operand in &boolean.values {
                    self.visit_tested(operand);
                }
            }
            Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => self.visit_tested(&unary.operand),
            _ => self.visit_measured(value),
        }
    }

    pub(super) fn visit_if(&mut self, statement: &'a StmtIf) {
        self.visit_tested(&statement.test);
        self.visit_body(&statement.body);
        for clause in &statement.elif_else_clauses {
            if let Some(test) = &clause.test {
                self.visit_tested(test);
            }
            self.visit_body(&clause.body);
        }
    }

    pub(super) fn visit_choice(&mut self, choice: &'a ExprIf) {
        self.visit_tested(&choice.test);
        self.visit_expr(&choice.body);
        self.visit_expr(&choice.orelse);
    }

    // Check a `range` or a dict view, which becomes an `Iterable` where the
    // code passes or returns it, and report whether `value` is one.
    pub(super) fn visit_iterable_source(&mut self, value: &'a Expr) -> bool {
        match self.form(value) {
            Form::Range(call) => {
                self.check_syntax(value);
                self.visit_arguments(&call.arguments);
            }
            Form::View(dict, _) => self.visit_expr(dict),
            Form::Members(class) => self.visit_enumeration(class),
            Form::Generator(_) | Form::Value => return false,
        }
        true
    }
}
