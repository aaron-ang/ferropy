//! Functions that `Callable` parameters borrow, and the lambdas and functions
//! that calls pass to those parameters.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, ExprLambda};
use ruff_text_size::Ranged;

use super::classes;
use super::dispatch;
use super::expr::{self, Typed};
use super::functions::boundary;
use super::operands::Operand;
use super::state::Kind;
use super::unpacking::unpacks;
use super::{Emitter, Mismatch, Signature, Unsupported};
use crate::analysis;
use crate::hir::resolve::builtins;
use crate::rust_type::{Callable, RustType};

// What a function value returns for its arguments.
struct Body {
    // The statements that run where the code passes the function: the
    // check that it is bound, or a lambda's defaults.
    setup: TokenStream,
    // The statements that bind a lambda's parameters.
    bindings: TokenStream,
    value: Typed,
}

impl Emitter<'_, '_> {
    // The representation of a parameter annotation. A `Callable` parameter
    // borrows the function it receives, unless the annotation leaves out its
    // parameters.
    pub(super) fn annotation(&self, annotation: &Expr) -> Result<RustType> {
        let Some(callable) = analysis::callable_annotation(&self.model, annotation) else {
            return self.ty(annotation);
        };
        let Some(params) = callable.params else {
            return Ok(RustType::Function);
        };
        // A function can receive and return any value its annotations
        // admit, such as a `bool` for `int`, and keeps its kind.
        let params = params
            .iter()
            .map(|param| self.ty(param).map(boundary))
            .collect::<Result<Vec<_>>>()?;
        let returns = boundary(self.ty(callable.returns)?);
        Ok(RustType::Callable(Callable::intern(params, returns)))
    }

    // Read a parameter that borrows a function. One that a generator or a
    // stored lambda reads holds the function instead, to outlive the call.
    fn function_local(&mut self, expr: &Expr) -> Result<Option<(TokenStream, &'static Callable)>> {
        let Expr::Name(name) = expr else {
            return Ok(None);
        };
        let key = name.id.as_str();
        let Some(local) = self.locals.get(key) else {
            return Ok(None);
        };
        let RustType::Callable(callable) = local.ty else {
            return Ok(None);
        };
        if self.generating > 0 {
            self.widen(key, name.range(), RustType::Function)?;
            return Ok(None);
        }
        let id = local.id();
        Ok(Some((quote!(#id), callable)))
    }

    // Call the function that a `Callable` parameter holds, as `call` does.
    pub(super) fn call_function_local(&mut self, call: &ExprCall) -> Result<Option<Typed>> {
        let Some((function, callable)) = self.function_local(&call.func)? else {
            return Ok(None);
        };
        // A `Callable` parameter that a call passes by position is a Rust
        // closure, which has no parameter names. A keyword or unpacked call
        // holds the function instead.
        if unpacks(call) || !call.arguments.keywords.is_empty() {
            if let Expr::Name(name) = call.func.as_ref() {
                self.widen(name.id.as_str(), name.range(), RustType::Function)?;
            }
            return Ok(None);
        }
        let args = call.arguments.args.as_ref();
        if args.len() != callable.params.len() {
            bail!(
                "{}: invalid call of a function value",
                self.location(call.start())
            );
        }
        let mut values = Vec::new();
        for (arg, &ty) in args.iter().zip(&callable.params) {
            values.push(self.expected(arg, ty)?);
        }
        Ok(Some((quote!(#function(#(#values),*)?), callable.returns)))
    }

    // Report whether the function being emitted takes a function, which
    // makes it generic over the function's type.
    fn takes_function(&self) -> bool {
        self.locals
            .values()
            .any(|local| matches!(local.ty, RustType::Callable(_)))
    }

    // Emit the function that a call passes for a parameter of type
    // `callable`: a lambda, a first-party function, a builtin, or the
    // function that a `Callable` parameter holds, after the statements that
    // must run first.
    pub(super) fn function_argument(
        &mut self,
        expr: &Expr,
        callable: &'static Callable,
    ) -> Result<(TokenStream, TokenStream)> {
        if let Some((code, found)) = self.function_local(expr)?
            && found == callable
        {
            return Ok((TokenStream::new(), code));
        }
        let ids = (0..callable.params.len())
            .map(|index| format_ident!("arg{index}"))
            .collect::<Vec<_>>();
        let args = ids
            .iter()
            .zip(&callable.params)
            .map(|(id, &ty)| (quote!(#id), ty))
            .collect::<Vec<_>>();
        let Body {
            setup,
            bindings,
            value,
        } = self.function_body(expr, args, callable.returns)?;
        let returns = callable.returns;
        let none = (quote!(()), RustType::None);
        let value = if value.1 == RustType::None && expr::convert(none, returns).is_none() {
            // ty lets only a function that never returns stand in here.
            let (call, _) = value;
            quote!({ #call; unreachable!() })
        } else {
            self.converted(value, returns, expr.start())?
        };
        let params = &callable.params;
        let closure = quote!(|#(#ids: #params),*| -> rt::Result<#returns> { #bindings Ok(#value) });
        // A closure that a generic function creates is generic too, so a
        // call that recurses through it would need a new copy of the
        // function at every depth. A trait object stops that.
        let function = if self.takes_function() {
            let bound = callable.bound();
            quote!(&(#closure) as &dyn #bound)
        } else {
            quote!(&(#closure))
        };
        Ok((setup, function))
    }

    // Emit the `key` function of an ordering call as a closure from a value
    // to its key, after the statements that must run first. A builtin
    // receives the value as `item`, the representation of the values.
    pub(super) fn key_function(
        &mut self,
        key: &Expr,
        item: RustType,
    ) -> Result<(TokenStream, TokenStream, RustType)> {
        let arg = if self.builtin_function(key) || self.builtin_method_read(key).is_some() {
            expr::unbox(quote!(item.clone()), item)?
        } else {
            (quote!(item.clone()), RustType::Value)
        };
        let Body {
            setup,
            bindings,
            value,
        } = self.function_body(key, vec![arg], RustType::Value)?;
        let returns = value.1;
        let value = expr::boxed(value);
        let closure = quote!(|item: &Value| -> rt::Result<Value> { #bindings Ok(#value) });
        Ok((setup, closure, returns))
    }

    // Report whether `function` names a builtin function or class, or a
    // method of a builtin class, which run as a call of them does.
    pub(super) fn builtin_function(&self, function: &Expr) -> bool {
        if self
            .program
            .library_function(self.module, function)
            .is_some()
        {
            return true;
        }
        match function {
            Expr::Name(name) => analysis::builtin(&self.model, function, &name.id),
            Expr::Attribute(attr) => analysis::builtin_class(&self.model, &attr.value).is_some(),
            _ => false,
        }
    }

    // Report whether `function` gives a class that code calls through its
    // value, since no code calls it with evaluated arguments directly.
    pub(super) fn calls_as_class(&self, function: &Expr) -> bool {
        let direct = matches!(
            analysis::builtin_class(&self.model, function),
            Some(class) if class != "Dict"
        );
        !direct && matches!(self.ty(function), Ok(RustType::Class))
    }

    // Call a builtin function, class or method with arguments that are
    // already evaluated, as a call of it does. A method takes its receiver
    // first.
    pub(super) fn builtin_value(
        &mut self,
        function: &Expr,
        args: Vec<Typed>,
        returns: RustType,
    ) -> Result<Typed> {
        let at = function.start();
        if args.iter().any(|&(_, ty)| ty == RustType::Iterable) {
            return Err(Unsupported::operation(
                function,
                "builtin function value that takes an `Iterable`",
            ));
        }
        let mut args = args.into_iter();
        if let Some(runtime) = self.program.library_function(self.module, function) {
            let args: Vec<_> = args.map(|arg| Operand::Value(arg, at)).collect();
            return self.library_call(function, runtime, args);
        }
        match function {
            Expr::Name(name) if name.id.as_str() == "bytes" => {
                let args = args.map(|arg| Operand::Value(arg, at)).collect();
                self.bytes_constructor(function, args, &[])
            }
            Expr::Name(name) => {
                let args: Vec<_> = args.map(|arg| Operand::Value(arg, at)).collect();
                // The caller converts the result to `returns`.
                self.builtin(function, &name.id, &args, RustType::Value)
            }
            Expr::Attribute(_) if builtins::str_class_method(&self.model, function) => {
                let args: Vec<_> = args.map(|arg| Operand::Value(arg, at)).collect();
                self.str_maketrans(function, &args)
            }
            Expr::Attribute(attr) => {
                let Some((code, ty)) = args.next() else {
                    return Err(Unsupported::operation(
                        function,
                        format!("method `{}` without a receiver", attr.attr),
                    ));
                };
                let class = match analysis::builtin_class(&self.model, &attr.value) {
                    Some("Str") => RustType::String,
                    Some("Bytes") => RustType::Bytes,
                    Some("List") => RustType::List,
                    Some("Dict") => RustType::Dict,
                    Some("Tuple") => RustType::Tuple,
                    Some("Set") => RustType::Set,
                    Some("FrozenSet") => RustType::FrozenSet,
                    Some("Slice") => RustType::Slice,
                    _ => RustType::Number,
                };
                let receiver = if ty.is_tagged() {
                    expr::unbox(code, class)?
                } else {
                    (code, ty)
                };
                let python = match attr.value.as_ref() {
                    Expr::Name(class) => class.id.to_string(),
                    _ => bail!("{}: expected a builtin class", self.location(at)),
                };
                self.builtin_method(
                    function,
                    receiver,
                    &python,
                    &attr.attr,
                    args.collect(),
                    returns,
                )
            }
            _ => bail!("{}: expected a builtin", self.location(at)),
        }
    }

    fn function_body(
        &mut self,
        function: &Expr,
        args: Vec<Typed>,
        returns: RustType,
    ) -> Result<Body> {
        self.unawaited(|scope| scope.called_body(function, args, returns))
    }

    fn called_body(
        &mut self,
        function: &Expr,
        args: Vec<Typed>,
        returns: RustType,
    ) -> Result<Body> {
        if let Expr::Lambda(lambda) = function {
            return self.lambda_body(lambda, args);
        }
        if let Some((code, callable)) = self.function_local(function)? {
            let mut values = Vec::new();
            for (arg, &ty) in args.into_iter().zip(&callable.params) {
                values.push(self.converted(received(arg, ty)?, ty, function.start())?);
            }
            return Ok(Body {
                setup: TokenStream::new(),
                bindings: TokenStream::new(),
                value: (quote!(#code(#(#values),*)?), callable.returns),
            });
        }
        if let Some((object, name)) = self.method_receiver(function)?
            && let Some(body) = self.method_body(function, object, &name, &args)?
        {
            return Ok(body);
        }
        if self.calls_as_class(function) {
            let (setup, value) = self.borrowed_value(function, args, returns)?;
            return Ok(Body {
                setup,
                bindings: TokenStream::new(),
                value,
            });
        }
        if self.builtin_function(function) {
            return Ok(Body {
                setup: self.library_guard(function)?.unwrap_or_default(),
                bindings: TokenStream::new(),
                value: self.builtin_value(function, args, returns)?,
            });
        }
        if let Some(attr) = self.builtin_method_read(function) {
            let (setup, receiver) = self.held_receiver(attr)?;
            let python = self.python_type(&attr.value);
            let value =
                self.builtin_method(function, receiver, &python, &attr.attr, args, returns)?;
            return Ok(Body {
                setup,
                bindings: TokenStream::new(),
                value,
            });
        }
        if !self.direct(function)? {
            let (setup, value) = self.borrowed_value(function, args, returns)?;
            return Ok(Body {
                setup,
                bindings: TokenStream::new(),
                value,
            });
        }
        let found = match function {
            Expr::Name(name) => self.named_function(function, name, "passing")?,
            Expr::Attribute(attr) => self.module_attribute_function(function, attr, "passing")?,
            _ => None,
        };
        let Some((sig, guard)) = found else {
            return Err(Mismatch::error(format!(
                "{}: expected a function",
                self.location(function.start())
            )));
        };
        Ok(Body {
            setup: guard.unwrap_or_default(),
            bindings: TokenStream::new(),
            value: self.invoke_values(function, sig, args)?,
        })
    }

    // The object and the name of the method that a call of `function` runs: the
    // `__call__` of an object, or a method that an object binds.
    fn method_receiver<'e>(&self, function: &'e Expr) -> Result<Option<(&'e Expr, String)>> {
        if self.holds_object(function)? {
            return Ok(Some((function, classes::CALL.to_owned())));
        }
        let Expr::Attribute(attr) = function else {
            return Ok(None);
        };
        if analysis::is_super(&self.model, &attr.value) || !self.holds_object(&attr.value)? {
            return Ok(None);
        }
        let name = self.classes.mangled(self.defining, &attr.attr);
        Ok(Some((&attr.value, name)))
    }

    // Report whether `expr` gives an object of a class of the program.
    fn holds_object(&self, expr: &Expr) -> Result<bool> {
        Ok(self.union_of(expr).is_some() || matches!(self.class_of(expr)?, Some((_, false))))
    }

    // Call the method `name` of the object that `object` gives, which the code
    // evaluates once, with `args`. Return `None` when a class of the object
    // decorates the method or holds the function as an attribute.
    fn method_body(
        &mut self,
        function: &Expr,
        object: &Expr,
        name: &str,
        args: &[Typed],
    ) -> Result<Option<Body>> {
        let Some(receivers) = self.ty(object)?.receivers() else {
            return Ok(None);
        };
        let Some(targets) = self.receiver_targets(receivers, name) else {
            return Ok(None);
        };
        let (code, receivers) = self.object_receivers(object)?;
        let id = format_ident!("h{}", function.start().to_u32());
        let value = self.dispatch(
            function.start(),
            &quote!(#id),
            receivers,
            |scope, concrete, object| {
                let target = targets.iter().find(|target| target.class == concrete);
                let target = target.expect("every class has the method");
                let (sig, passed) = (target.sig.clone(), target.passed);
                let mut values = args.to_vec();
                if passed == dispatch::Passed::Bound {
                    let object = if sig.borrowed[sig.captures.len()] {
                        object
                    } else {
                        quote!(#object.clone())
                    };
                    values.insert(0, (object, scope.program.classes.exact(concrete)));
                }
                scope.invoke_values(function, sig, values)
            },
        )?;
        Ok(Some(Body {
            setup: quote!(let #id = (#code).clone();),
            bindings: TokenStream::new(),
            value,
        }))
    }

    fn lambda_body(&mut self, lambda: &ExprLambda, args: Vec<Typed>) -> Result<Body> {
        let parameters = lambda
            .parameters
            .as_deref()
            .map_or_else(Vec::new, |parameters| {
                parameters.iter_non_variadic_params().collect()
            });
        if parameters.len() != args.len() {
            return Err(Mismatch::error(format!(
                "{}: invalid lambda",
                self.location(lambda.start())
            )));
        }
        // Python evaluates every default where the lambda is. ty types a
        // parameter that only its default sets as `Unknown`, so every
        // parameter takes an argument and no call reads a default.
        let mut setup = TokenStream::new();
        for default in parameters
            .iter()
            .filter_map(|parameter| parameter.default.as_deref())
        {
            let (code, _) = self.expr(default)?;
            setup.extend(quote!(let _ = #code;));
        }
        let mut params = Vec::new();
        let mut values = Vec::new();
        for (parameter, arg) in parameters.iter().zip(args) {
            let fitted = self.fit(arg, self.ty(*parameter)?, lambda)?;
            params.push((parameter.name().as_str(), fitted.1));
            values.push(fitted);
        }
        let (value, scope) =
            self.lambda_scope(lambda, &params, |emitter| emitter.expr(&lambda.body))?;
        let mut bindings = TokenStream::new();
        for ((id, ty, mutable), arg) in scope.params.into_iter().zip(values) {
            let qualifier = mutable.then(|| quote!(mut));
            let value = self.converted(arg, ty, lambda.start())?;
            bindings.extend(quote!(let #qualifier #id: #ty = #value;));
        }
        bindings.extend(scope.locals);
        Ok(Body {
            setup,
            bindings,
            value,
        })
    }

    // Call a first-party function with arguments that are already
    // evaluated, filling in its captures and defaults.
    fn invoke_values(
        &mut self,
        function: &Expr,
        mut sig: Signature,
        args: Vec<Typed>,
    ) -> Result<Typed> {
        let at = function.start();
        let mut arguments = self.capture_arguments(&mut sig, at)?;
        let first = sig.captures.len();
        let mut args = args.into_iter();
        for (index, (code, ty)) in (first..sig.positions()).zip(args.by_ref()) {
            let target = sig.params[index];
            let value = received((code, ty), target)?;
            arguments[index] = Some((at, value));
        }
        let rest = args.map(expr::boxed).collect::<Vec<_>>();
        if let Some(index) = sig.variadic(Kind::Variadic) {
            let items = quote!(PyTuple::new(vec![#(#rest),*]));
            arguments[index] = Some((at, (items, RustType::Tuple)));
        } else if !rest.is_empty() {
            return Err(Mismatch::error(format!(
                "{}: too many arguments",
                self.location(at)
            )));
        }
        if let Some(index) = sig.variadic(Kind::Keywords) {
            arguments[index] = Some((at, (quote!(PyDict::new()), RustType::Dict)));
        }
        for (index, argument) in arguments.iter_mut().enumerate() {
            if argument.is_none() {
                *argument = Some((at, self.fallback(&sig, index, at)?));
            }
        }
        let reachable = vec![true; arguments.len()];
        self.call_copy(sig, arguments, &reachable, &[])
    }

    // Convert an argument to a parameter annotated `target`, and return the
    // representation it takes. As in a call, an argument outside the
    // annotation's exact representation, such as a `bool` for `int`, takes
    // the wider one that keeps its kind.
    fn fit(&self, value: Typed, target: RustType, at: &impl Ranged) -> Result<Typed> {
        let (code, ty) = received(value, target)?;
        let fitted = if target.join(ty) == target {
            target
        } else {
            boundary(target)
        };
        Ok((self.converted((code, ty), fitted, at.start())?, fitted))
    }
}

// Give an argument that a generic function passes as a tagged value the
// representation of the parameter that receives it. A method that a subclass
// inherits passes an object of type `Self` as one of its own class.
fn received((code, ty): Typed, target: RustType) -> Result<Typed> {
    match target {
        _ if !ty.is_tagged() => expr::cast((code, ty), target),
        RustType::Callable(_) => expr::unbox(code, RustType::Function),
        _ => expr::unbox(code, target),
    }
}
