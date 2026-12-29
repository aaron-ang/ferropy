//! Check loops and the other code that iterates a value.

use ruff_python_ast::{Expr, ExprCall, ExprContext, ExprGenerator, StmtFor, visitor::Visitor};
use ruff_text_size::Ranged;

use super::{Validator, names};
use crate::codegen::containers;
use crate::{
    analysis::{self, aliases::InferredType, dunder::Dunder},
    rust_type::RustType,
    syntax::Unsupported,
};

impl<'a> Validator<'a, '_> {
    // Report whether `iter` is an object, or a union of objects, whose class
    // or a subclass lacks an `__iter__`, which the emitter cannot iterate.
    pub(super) fn uniterable_object(&self, iter: &Expr) -> bool {
        Self::object_classes(self.operand_type(iter))
            .into_iter()
            .flat_map(|class| self.program.classes.family(class))
            .any(|concrete| self.classes.defined(concrete, Dunder::Iter).is_none())
    }

    pub(super) fn visit_iteration(&mut self, iter: &'a Expr, target: &'a Expr) {
        // ty takes an object with `__getitem__` for an iterable, but the emitter
        // iterates an object only through its `__iter__`.
        if self.uniterable_object(iter) {
            self.unsupported(
                iter.range(),
                &Unsupported::new("iterating over an object", false),
            );
        }
        self.check_iterated_unpacking(target, iter);
        let mut value = iter;
        if let Expr::Generator(generator) = iter {
            self.visit_consumed(iter, generator);
            value = &generator.elt;
        } else if let Expr::Call(call) = iter
            && analysis::builtin(self.model, &call.func, "range")
        {
            self.check_syntax(iter);
            self.visit_call_arguments(call, false);
            if !target.is_name_expr() {
                self.unsupported(
                    target.range(),
                    &Unsupported::new(
                        "`for` loop over `range` with a target other than a name",
                        false,
                    ),
                );
                self.taint(target);
                self.visit_expr(target);
                return;
            }
            // Nothing checks the type of the `range`, which has no
            // representation, so the target reports its own type.
            self.visit_target(target, None);
            return;
        } else if let Some(dict) = self.dict_view(iter) {
            // Nothing checks the view, so the target is checked against the
            // dict and reports its own type.
            self.visit_expr(dict);
            value = dict;
        } else {
            self.holders.insert(iter.range());
            self.check_union(iter);
            self.visit_expr(iter);
        }
        self.visit_iterated_target(target, value);
    }

    // Visit the iterable that `min`, `max` or `sorted` orders. The emitter
    // runs a `range`, a dict view or a generator expression there without a
    // value of its type.
    pub(super) fn visit_ordered_iterable(&mut self, iterable: &'a Expr) {
        if let Expr::Call(call) = iterable
            && analysis::builtin(self.model, &call.func, "range")
        {
            self.check_syntax(iterable);
            self.visit_arguments(&call.arguments);
        } else if let Expr::Generator(generator) = iterable {
            self.visit_consumed(iterable, generator);
        } else if let Some(dict) = self.dict_view(iterable) {
            self.visit_expr(dict);
        } else {
            self.holders.insert(iterable.range());
            self.visit_expr(iterable);
        }
    }

    fn dict_view<'e>(&self, expr: &'e Expr) -> Option<&'e Expr> {
        let Expr::Call(call) = expr else {
            return None;
        };
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return None;
        };
        let ty = attr.value.inferred_type(self.model)?;
        let is_dict = self.rust_type(ty) == Ok(RustType::Dict);
        (is_dict
            && call.arguments.is_empty()
            && matches!(attr.attr.as_str(), "keys" | "values" | "items"))
        .then_some(attr.value.as_ref())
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

    // Report whether a call iterates the positional argument at `index` where
    // it is written. `sum` iterates its first argument only, because its start
    // is not an iterable.
    pub(super) fn consumes_argument(&self, call: &ExprCall, index: usize) -> bool {
        if analysis::builtin(self.model, &call.func, "sum") {
            return index == 0;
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
            return receiver == Some(RustType::Bytes);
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

    // Check a value whose entries `dict`, `dict.update` or `|=` adds to a dict.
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
                "a dict built from an object whose class or subclass sets `keys` in another way"
            }
            Some(RustType::Value | RustType::Iterable) => {
                let pairs = (0..self.classes.entries.len())
                    .all(|class| self.classes.mapping(class) == Some(false));
                if pairs {
                    return;
                }
                "a dict built from a value that can be an object with `keys`"
            }
            _ => return,
        };
        self.unsupported(value.range(), &Unsupported::new(construct, false));
    }

    pub(super) fn iterable_source(&self, value: &Expr) -> bool {
        self.dict_view(value).is_some()
            || value
                .as_call_expr()
                .is_some_and(|call| analysis::builtin(self.model, &call.func, "range"))
    }

    // Check a `range` or a dict view, which becomes an `Iterable` where the
    // code passes or returns it, and report whether `value` is one.
    pub(super) fn visit_iterable_source(&mut self, value: &'a Expr) -> bool {
        if let Expr::Call(call) = value
            && analysis::builtin(self.model, &call.func, "range")
        {
            self.check_syntax(value);
            self.visit_arguments(&call.arguments);
        } else if let Some(dict) = self.dict_view(value) {
            self.visit_expr(dict);
        } else {
            return false;
        }
        true
    }
}
