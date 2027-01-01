//! Check calls and their arguments.

use ruff_python_ast::{Expr, ExprAttribute, ExprCall, visitor::Visitor};
use ruff_text_size::Ranged;

use ty_python_semantic::types::Type;

use super::Validator;
use super::function_values::simple_parameters;
use crate::{
    analysis::{self, aliases::InferredType, classes::specializes, dynamic, exceptions, narrowing},
    hir::{builtins, resolve::builtins as resolve_builtins},
    library::{self, Operation},
    program::FunctionRead,
    rust_type::RustType,
    syntax::{self, Unsupported},
};

impl<'a> Validator<'a, '_> {
    // Check a call of `isinstance` or `issubclass`, named `test`. A class that
    // the call names needs no check as a value.
    pub(super) fn visit_class_test(&mut self, test: &str, value: &'a Expr, classes: &'a Expr) {
        for arg in [value, classes] {
            if arg.is_starred_expr() {
                self.unsupported(arg.range(), &syntax::starred_argument());
            }
        }
        self.visit_expr(value);
        if classes.is_starred_expr() {
            return;
        }
        let names = exceptions::named(classes);
        if test == "isinstance"
            && let Some(unsupported) = narrowing::unproven(
                self.model,
                self.classes,
                &self.program.classes,
                self.class,
                value,
                names,
            )
        {
            self.unsupported(value.range(), &unsupported);
        }
        for name in names {
            if let Some([class, ..]) = self.exception_line(name).as_deref() {
                if let Some(planned) = exceptions::missing(class) {
                    let construct = format!("`{test}` with `{class}`");
                    self.unsupported(name.range(), &Unsupported::new(construct, planned));
                }
            } else if !analysis::names_builtin_class(self.model, name)
                && self.named_class(name).is_none()
                && !self.reads_alias(name)
            {
                if self.takes_classes(name) {
                    self.visit_expr(name);
                } else {
                    let construct = format!("`{test}` with a value other than a class or a tuple");
                    self.unsupported(name.range(), &Unsupported::new(construct, true));
                }
            }
        }
    }

    // Report whether `expr` gives a class or a tuple, which can hold classes, or
    // has an error of its own.
    pub(super) fn takes_classes(&self, expr: &Expr) -> bool {
        if !self.typed || self.ty_errors.contains(&expr.range()) {
            return true;
        }
        let ty = expr.inferred_type(self.model);
        ty.is_some_and(|ty| {
            matches!(
                self.rust_type(ty),
                Ok(RustType::Class | RustType::Tuple | RustType::Value)
            )
        })
    }

    // Report whether `callee` is a function value that a name holds, or a method
    // of a program class, which a call passes its keywords to. A method of a
    // builtin type takes its own keywords, which the emitter checks.
    fn holds_callable(&self, callee: &Expr) -> bool {
        let ty = callee.inferred_type(self.model);
        let function = ty.is_some_and(|ty| {
            matches!(
                self.rust_type(ty),
                Ok(RustType::Function | RustType::WeakRef | RustType::Value)
            )
        });
        function
            && match callee {
                Expr::Attribute(attr) => matches!(
                    self.receiver(attr),
                    Some(RustType::Object(_) | RustType::Union(_) | RustType::Class)
                ),
                _ => true,
            }
    }

    // The Rust type of the value whose attribute `attr` reads.
    pub(super) fn receiver(&self, attr: &ExprAttribute) -> Option<RustType> {
        let ty = attr.value.inferred_type(self.model)?;
        self.rust_type(ty).ok()
    }

    // Direct callee names and module qualifiers don't need scalar
    // mappings. `computed_modules` checks any other expression that yields a
    // module, such as `__import__("m")`.
    pub(super) fn visit_callee(&mut self, callee: &'a Expr) {
        match callee {
            Expr::Name(_) => {
                let ty = callee.inferred_type(self.model);
                if ty.is_some_and(|ty| dynamic::is_any(self.model.db(), ty)) {
                    self.check_type(callee);
                }
            }
            Expr::Subscript(_) if self.generic_class(callee).is_some() => {}
            _ if analysis::object_setattr(self.model, callee) => {}
            Expr::Attribute(attr) if library::module_of(self.model, &attr.value).is_some() => {
                self.library_attribute(callee, attr);
            }
            Expr::Attribute(attr) if self.object_attribute(attr, true) => {}
            Expr::Attribute(attr) => {
                let qualifier = matches!(
                    attr.value.inferred_type(self.model),
                    Some(Type::ModuleLiteral(_))
                );
                if let Some(method) = self.generator_method(callee) {
                    // A statement that calls it takes `visit_driven` instead.
                    // ty gives `None`, though from Python 3.13 the result is
                    // what the coroutine returns.
                    if method == "close" && self.receiver(attr) == Some(RustType::Coroutine) {
                        let construct = "result of a coroutine's `close`";
                        self.unsupported(callee.range(), &Unsupported::new(construct, true));
                    }
                    self.holders.insert(attr.value.range());
                }
                if !qualifier
                    && !resolve_builtins::bytes_class_method(self.model, callee)
                    && !resolve_builtins::str_class_method(self.model, callee)
                    && !resolve_builtins::dict_class_method(self.model, callee)
                {
                    self.visit_expr(&attr.value);
                }
            }
            other => self.visit_expr(other),
        }
    }

    // Report whether a call takes a generator or a range that it keeps, as the
    // lazy builtins do, or the `iter` and `next` builtins.
    fn takes_lazily(&self, call: &ExprCall) -> bool {
        [
            "iter",
            "next",
            "enumerate",
            "zip",
            "map",
            "filter",
            "reversed",
        ]
        .iter()
        .any(|name| analysis::builtin(self.model, &call.func, name))
    }

    // Report whether the positional argument at `index` is iterated as an
    // iterable (rather than treated as a mapping, integer length, or iterator
    // stepped directly).
    fn iterates_argument(&self, call: &ExprCall, index: usize, consumes: bool) -> bool {
        if consumes
            && !self.takes_keywords(call)
            && !analysis::builtin(self.model, &call.func, "bytes")
        {
            return true;
        }
        (index == 0
            && call.arguments.args.len() == 1
            && analysis::builtin(self.model, &call.func, "iter"))
            || (index == 0 && analysis::builtin(self.model, &call.func, "enumerate"))
            || analysis::builtin(self.model, &call.func, "zip")
            || (index >= 1 && analysis::builtin(self.model, &call.func, "map"))
            || (index == 1 && analysis::builtin(self.model, &call.func, "filter"))
    }

    // Check the mappings that a call unpacks, or that a dict takes the entries
    // of. `forwards` tells whether the callee takes `**` as an own function.
    fn check_merged_entries(&mut self, call: &'a ExprCall, forwards: bool) {
        let merges = self.takes_keywords(call);
        if merges {
            for value in &call.arguments.args {
                self.check_entries(value);
            }
        }
        if merges || forwards {
            for keyword in &call.arguments.keywords {
                if keyword.arg.is_none() {
                    self.check_entries(&keyword.value);
                }
            }
        }
    }

    // Reject the starred arguments of a call that spreads none of them. The
    // emitter spreads them only into `print`, `zip`, the iterables of `map`,
    // exceptions and the functions that forward them.
    fn check_starred_arguments(&mut self, call: &'a ExprCall, spreads: bool) {
        let spread = ["zip", "map", "print"]
            .iter()
            .any(|name| analysis::builtin(self.model, &call.func, name));
        if spreads || spread {
            return;
        }
        for arg in call
            .arguments
            .args
            .iter()
            .filter(|arg| arg.is_starred_expr())
        {
            self.unsupported(arg.range(), &syntax::starred_argument());
        }
    }

    // Visit a call's arguments. The emitter passes keyword arguments and
    // `**` mappings to the program's own functions and to the functions that
    // a variable, a container or a class holds, and `print`'s `sep`, `end` and
    // `flush`, and reports the others.
    pub(super) fn visit_call_arguments(&mut self, call: &'a ExprCall, print: bool) {
        let own = self.own_function(&call.func);
        self.check_type_call(call);
        let raisable = self.check_exception_call(call);
        let matches = self.check_group_call(call);
        // A function that a parameter, a variable or a container holds receives
        // the arguments that an own function does, but an exception also keeps
        // those of its class.
        let passed = own && !raisable
            || self.program.function_read(self.module, &call.func) == FunctionRead::Stored
                && self.holds_callable(&call.func)
            || self.held_class(&call.func);
        // A decorated method takes keywords and unpacked arguments as a stored
        // function does.
        let decorated =
            matches!(call.func.as_ref(), Expr::Attribute(attr) if self.reads_decorated(attr));
        let forwards = own || passed || decorated;
        // The runtime's functions take the arguments that an own function does:
        // keywords by name, and starred and `**` arguments.
        // `asyncio.gather` takes starred arguments, and the other functions of
        // `asyncio` neither.
        let library_function = self
            .program
            .library_function(self.module, &call.func)
            .filter(|function| function.operation.is_none());
        let gathers = self.asyncio(&call.func) == Some(Operation::Gather);
        let spreads = forwards || raisable || gathers || library_function.is_some();
        self.check_starred_arguments(call, spreads);
        // `iter` and `next` take a generator that a name holds, without
        // consuming its items in the call, and so do the lazy builtins, which
        // keep it.
        let takes = self.takes_lazily(call);
        self.check_merged_entries(call, forwards || library_function.is_some());
        let ordering = ["min", "max", "sorted"]
            .iter()
            .any(|name| analysis::builtin(self.model, &call.func, name));
        match call.arguments.args.as_ref() {
            [iterable] if ordering => {
                self.check_later_assignments(call, 0);
                self.visit_iterated(iterable);
            }
            [value] if self.visit_measurement(call, value) => {}
            _ if matches => {}
            _ if self.throws(call) => self.visit_thrown(call),
            args => {
                let map = analysis::builtin(self.model, &call.func, "map");
                let filter = analysis::builtin(self.model, &call.func, "filter");
                let calls = args.len() == 2 && analysis::builtin(self.model, &call.func, "iter");
                // A builtin function takes one item of each iterable, and the
                // emitter counts them, so it does not take starred ones.
                if map && args.iter().any(Expr::is_starred_expr) && self.builtin_callee(&args[0]) {
                    let construct = "a builtin function with starred iterables";
                    self.unsupported(call.range(), &Unsupported::new(construct, false));
                }
                for (index, arg) in args.iter().enumerate() {
                    if index == 0 && (map || filter || calls) {
                        if map && arg.is_starred_expr() {
                            self.unsupported(arg.range(), &syntax::starred_argument());
                        }
                        self.visit_function_value(arg);
                        continue;
                    }
                    let consumes = self.consumes_argument(call, index);
                    // The sentinel of `iter` is a value to compare with.
                    let takes = takes && !calls;
                    if self.iterates_argument(call, index, consumes) && !arg.is_starred_expr() {
                        self.check_iterated(arg);
                    }
                    if consumes || passed || takes {
                        self.holders.insert(arg.range());
                    }
                    match arg {
                        Expr::Generator(generator) if consumes => {
                            self.check_later_assignments(call, index);
                            self.visit_consumed(arg, generator);
                        }
                        _ if passed || raisable && self.function_value(arg) => {
                            self.visit_own_argument(arg);
                        }
                        _ if (consumes || takes) && self.visit_iterable_source(arg) => {}
                        _ => self.visit_expr(arg),
                    }
                }
            }
        }
        let builtin = self.builtin_keywords(&call.func);
        for keyword in &call.arguments.keywords {
            let accepted = match &keyword.arg {
                Some(name) if print => matches!(name.as_str(), "sep" | "end" | "flush"),
                Some(name) if builtin.contains(&name.as_str()) => {
                    self.visit_builtin_keyword(name, &keyword.value);
                    continue;
                }
                Some(name)
                    if library_function.is_some_and(|function| function.accepts_keyword(name)) =>
                {
                    self.visit_expr(&keyword.value);
                    continue;
                }
                _ if self.takes_keywords(call) => {
                    self.visit_expr(&keyword.value);
                    continue;
                }
                _ => forwards || library_function.is_some(),
            };
            if accepted && (own || passed) && keyword.arg.is_some() {
                self.holders.insert(keyword.value.range());
                self.visit_own_argument(&keyword.value);
            } else if accepted || raisable {
                self.visit_expr(&keyword.value);
            } else {
                self.visit_keyword(keyword);
            }
        }
    }

    // Check a keyword argument that the emitter accepts for a builtin.
    fn visit_builtin_keyword(&mut self, name: &str, value: &'a Expr) {
        match name {
            "key" => self.visit_key(value),
            "iterable" => {
                self.holders.insert(value.range());
                if !self.visit_iterable_source(value) {
                    self.visit_expr(value);
                }
            }
            _ => self.visit_expr(value),
        }
    }

    fn check_type_call(&mut self, call: &ExprCall) {
        let names_type = self
            .program
            .builtin_source(self.module, &call.func)
            .is_some_and(|(module, class)| {
                analysis::builtin(&self.program.modules[module].model, class, "type")
            });
        if names_type && call.arguments.len() > 1 {
            let construct = Unsupported::new("creating a class with `type`", false);
            self.unsupported(call.range(), &construct);
        }
        if let Some(ty) = call.func.inferred_type(self.model)
            && let Some((class, true)) = self.classes.exact(self.model, ty, self.class)
            && self.classes.is_metaclass(class)
        {
            let construct =
                Unsupported::new("creating a class dynamically by calling a metaclass", false);
            self.unsupported(call.range(), &construct);
        }
    }

    // Report whether `callee` is a class that the emitter cannot name statically,
    // because a variable, an item, an attribute or a call result holds it.
    pub(super) fn held_class(&self, callee: &Expr) -> bool {
        let Some(ty) = callee.inferred_type(self.model) else {
            return false;
        };
        self.rust_type(ty) == Ok(RustType::Class)
            && !specializes(self.model, callee)
            // A call of an alias of a built-in class goes through its value.
            && (!self.program.names_class_statically(self.module, callee)
                || self.program.aliased_builtin(self.module, callee).is_some())
            && !self.builtin_callee(callee)
    }

    // Report whether `callee` names a builtin function, class or method, which
    // the emitter calls as a call of it does.
    fn builtin_callee(&self, callee: &Expr) -> bool {
        match callee {
            Expr::Name(name) => analysis::builtin(self.model, callee, &name.id),
            Expr::Attribute(attr) => analysis::builtin_class(self.model, &attr.value).is_some(),
            _ => false,
        }
    }

    // The keyword arguments that the emitter accepts for a builtin function
    // or method callee.
    fn builtin_keywords(&self, callee: &Expr) -> &'static [&'static str] {
        let builtin = |name| analysis::builtin(self.model, callee, name);
        if let Some(operation) = self.asyncio(callee) {
            operation.keywords()
        } else if builtin("min") || builtin("max") {
            &["default", "key"]
        } else if builtin("sorted") || self.list_sort(callee) {
            &["reverse", "key"]
        } else if builtin("sum") {
            &["start"]
        } else if builtin("enumerate") {
            &["iterable", "start"]
        } else if builtin("zip") || builtin("map") {
            &["strict"]
        } else if builtin("bytes") {
            builtins::method_parameters(None, "bytes").unwrap_or_default()
        } else if builtin("pow") {
            builtins::method_parameters(None, "pow").unwrap_or_default()
        } else if builtin("round") {
            builtins::method_parameters(None, "round").unwrap_or_default()
        } else if let Expr::Attribute(attr) = callee {
            if attr.attr.as_str() == "cancel" && self.receiver(attr) == Some(RustType::Future) {
                return &["msg"];
            }
            builtins::method_parameters(self.receiver(attr), &attr.attr).unwrap_or_default()
        } else {
            &[]
        }
    }

    // Check the `key` function of an ordering call: `None`, a function, or
    // a lambda, whose parameter types ty infers from the values.
    fn visit_key(&mut self, key: &'a Expr) {
        let Expr::Lambda(lambda) = key else {
            if !matches!(key, Expr::NoneLiteral(_)) {
                self.visit_function_value(key);
            }
            return;
        };
        // The key takes one argument, and the others take their defaults.
        let single = lambda.parameters.as_deref().is_some_and(|parameters| {
            let positional = parameters.posonlyargs.iter().chain(&parameters.args);
            let required = positional
                .clone()
                .filter(|parameter| parameter.default.is_none())
                .count();
            positional.count() >= 1 && required <= 1
        });
        if single || !simple_parameters(lambda) {
            self.visit_function_value(key);
        } else {
            let construct = "`key` lambda without exactly one positional parameter";
            self.unsupported(key.range(), &Unsupported::new(construct, false));
            self.untyped(|validator| validator.visit_expr(&lambda.body));
        }
    }

    // Check an argument of the program's own function. ty passes a `range`
    // or a dict view only to an `Iterable` parameter or a type variable, and
    // the emitter reports the latter.
    fn visit_own_argument(&mut self, arg: &'a Expr) {
        if !self.visit_iterable_source(arg) {
            self.visit_function_value(arg);
        }
    }

    fn list_sort(&self, callee: &Expr) -> bool {
        let Expr::Attribute(attr) = callee else {
            return false;
        };
        attr.attr.as_str() == "sort"
            && attr
                .value
                .inferred_type(self.model)
                .is_some_and(|ty| self.rust_type(ty) == Ok(RustType::List))
    }

    // Report whether a callee is a method of an object or a class of the
    // program.
    pub(super) fn own_method(&self, callee: &Expr) -> bool {
        if self.is_object_instance(callee) || self.union_object(callee) {
            return true;
        }
        let Expr::Attribute(attr) = callee else {
            return false;
        };
        if self.holds_function(attr) || self.reads_decorated(attr) {
            return false;
        }
        analysis::is_super(self.model, &attr.value)
            || self.union_object(&attr.value)
            || attr
                .value
                .inferred_type(self.model)
                .is_some_and(|ty| self.classes.exact(self.model, ty, self.class).is_some())
    }

    // Report whether `expr` is a union of classes, whose methods the emitter
    // calls with keywords.
    fn union_object(&self, expr: &Expr) -> bool {
        expr.inferred_type(self.model)
            .is_some_and(|ty| matches!(self.rust_type(ty), Ok(RustType::Union(_))))
    }

    // Report whether a callee names, directly or through its module, a
    // function the program defines.
    pub(super) fn own_function(&self, callee: &Expr) -> bool {
        if self.generic_class(callee).is_some() || self.own_method(callee) {
            return true;
        }
        let named = match callee {
            Expr::Name(_) => true,
            Expr::Attribute(attr) => matches!(
                attr.value.inferred_type(self.model),
                Some(Type::ModuleLiteral(_))
            ),
            _ => false,
        };
        let db = self.model.db();
        let Some(ty @ Type::FunctionLiteral(_)) = callee.inferred_type(self.model) else {
            return false;
        };
        named
            && self.program.function_read(self.module, callee) != FunctionRead::Stored
            && ty
                .definition(db, &self.environment)
                .and_then(|definition| definition.definition())
                .is_some_and(|definition| self.program.module_index(definition.file(db)).is_some())
    }
}
