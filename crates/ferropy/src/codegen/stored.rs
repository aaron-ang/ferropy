//! Functions that variables, containers and tagged values hold: the handles
//! that code reading a function as a value makes, and the calls of them.

use std::{
    collections::{BTreeSet, HashSet},
    iter,
};

use anyhow::Result;
use proc_macro2::{Ident, Literal, Span, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, ExprLambda, StmtFunctionDef};
use ruff_text_size::{Ranged, TextSize};

use super::expr::{self, Typed};
use super::functions::{self, boundary};
use super::operands::{self, Operand};
use super::state::{Capture, Fallback, Kind};
use super::unpacking::{self, unpacks};
use super::{Emitter, Signature, Unsupported, classes, comprehensions, enums, imports};
use crate::analysis::{self, closure, decorators};
use crate::hir::resolve::{builtin_methods as resolve_methods, types as resolve_types};
use crate::program::FunctionRead;
use crate::rust_type::{Class, Receivers, RustType};

// The builtin functions that take one argument of any type and can be stored.
const BUILTINS: [&str; 5] = ["abs", "ascii", "hash", "len", "repr"];

// A parameter of a stored function, which receives a tagged value.
struct Parameter {
    name: String,
    kind: Kind,
    // The type of the annotation.
    ty: RustType,
    // The classes that the annotation admits, if `ty` does not tell them.
    admitted: Option<expr::Admitted>,
    // The value of the default where the function is made.
    default: Option<Typed>,
}

// The arguments of a call of a function that a variable, a container or a
// class holds, as the call passes them.
pub(super) enum Passing {
    // The values of the positional arguments, then those of the keyword
    // arguments, which `names` names in order.
    Values {
        values: Vec<TokenStream>,
        names: Vec<String>,
    },
    // The arguments of a call that unpacks, which the statements merge into
    // `rest` in source order before the call.
    Merged(Vec<TokenStream>),
}

impl Passing {
    // The call of the method `callee` for `object`, which the statements of
    // `name`'s call evaluate first, when the call unpacks, as `evaluated` does.
    pub(super) fn bound_in_place(
        &self,
        callee: &TokenStream,
        object: TokenStream,
        name: &str,
    ) -> TokenStream {
        match self {
            Self::Values { .. } => self.call(callee, Some(object)),
            Self::Merged(statements) => {
                let call = self.call(callee, Some(quote!(object)));
                quote! {{
                    let object = #object;
                    let mut rest = rt::arguments::Arguments::new(#name);
                    #(#statements)*
                    #call
                }}
            }
        }
    }

    // The code that evaluates the arguments of a call of `callee`, a function
    // value that the call evaluates first.
    pub(super) fn evaluated(&self, callee: &TokenStream) -> TokenStream {
        match self {
            Self::Values { .. } => self.call(callee, None),
            Self::Merged(statements) => {
                let call = self.call(&quote!(callee), None);
                quote! {{
                    let callee = &#callee;
                    let mut rest = rt::arguments::Arguments::new(callee.name());
                    #(#statements)*
                    #call
                }}
            }
        }
    }

    // Call `type.__call__` on `callee` (a `rt::Class`), bypassing any
    // metaclass `__call__`.
    pub(super) fn evaluated_type(&self, callee: &TokenStream) -> TokenStream {
        match self {
            Self::Values { values, names } => {
                let names = names.iter().map(String::as_str);
                if names.len() == 0 {
                    quote!(#callee.call_type(&mut [#(#values),*])?)
                } else {
                    quote!(#callee.call_type_named(&mut [#(#values),*], &[#(#names),*])?)
                }
            }
            Self::Merged(statements) => quote! {{
                let callee = #callee;
                let mut rest = rt::arguments::Arguments::new(callee.name());
                #(#statements)*
                callee.call_type_unpacked(rest)?
            }},
        }
    }

    // The call of `callee` with these arguments, after `object` when the
    // function is a method. The values, and `rest` when they are merged, are
    // in scope.
    pub(super) fn call(&self, callee: &TokenStream, object: Option<TokenStream>) -> TokenStream {
        match self {
            Self::Values { values, names } => {
                let bound = object.is_some();
                let values: Vec<TokenStream> = object.into_iter().chain(values.clone()).collect();
                let names = names.iter().map(String::as_str);
                match (bound, names.len()) {
                    (false, 0) => quote!(#callee.call(&mut [#(#values),*])?),
                    (false, _) => {
                        quote!(#callee.call_named(&mut [#(#values),*], &[#(#names),*])?)
                    }
                    (true, 0) => quote!(#callee.call_bound(&mut [#(#values),*])?),
                    (true, _) => {
                        quote!(#callee.call_bound_named(&mut [#(#values),*], &[#(#names),*])?)
                    }
                }
            }
            Self::Merged(_) => match object {
                None => quote!(#callee.call_unpacked(rest)?),
                Some(object) => quote!(#callee.call_bound_unpacked(#object, rest)?),
            },
        }
    }
}

impl Emitter<'_, '_> {
    // Make the function that `expr` names, or that a lambda defines, a value,
    // or return `None` for any other expression.
    pub(super) fn function_value(&mut self, expr: &Expr) -> Result<Option<Typed>> {
        let is_function_literal = match expr {
            Expr::Lambda(lambda) => return self.stored_lambda(lambda).map(Some),
            Expr::Name(_) | Expr::Attribute(_) => {
                resolve_types::is_function_literal(&self.resolve(), expr)
            }
            _ => return Ok(None),
        };
        if let Some(attr) = self.builtin_method_read(expr) {
            let taken = resolve_methods::argument_types(&self.resolve(), attr);
            return self
                .stored_builtin_method(attr, &Operand::Expr(&attr.value), &attr.attr, taken)
                .map(Some);
        }
        if self.builtin_function(crate::hir::nodes::ExprNode::from_ast(expr)) {
            return if is_function_literal {
                // `class_reference` reads a built-in class.
                self.stored_builtin(expr).map(Some)
            } else {
                Ok(None)
            };
        }
        if !is_function_literal || !self.direct(expr)? {
            return Ok(None);
        }
        let found = match expr {
            Expr::Name(name) => {
                let found = self.named_function(expr, name, "reading")?;
                if found.is_none() {
                    return Ok(Some((quote!(unreachable!()), RustType::Function)));
                }
                found
            }
            Expr::Attribute(attr) => self.module_attribute_function(expr, attr, "reading")?,
            _ => None,
        };
        let Some((sig, guard)) = found else {
            return Ok(None);
        };
        check_storable(&sig, expr)?;
        if decorators::overloaded(self.program, sig.module, &sig.name) {
            return Err(Unsupported::operation(
                expr,
                "an overloaded function as a value",
            ));
        }
        if !sig.stored {
            self.update_signature(sig.module, &sig.name, |sig| sig.stored = true);
        }
        let nested = expr
            .as_name_expr()
            .and_then(|name| self.nested.get(name.id.as_str()))
            .is_some_and(|key| *key == sig.name);
        let value = if nested {
            self.nested_value(expr, &sig)?
        } else {
            let path = sig.item(self.shared, self.module, &value_id(&sig));
            (quote!(#path()), RustType::Function)
        };
        Ok(Some(imports::guarded(guard, value)))
    }

    // Report whether `expr` names its function, so code can use the function
    // without a value for it.
    pub(super) fn direct(&self, expr: &Expr) -> Result<bool> {
        match self.program.function_read(self.module, expr) {
            FunctionRead::Direct => Ok(true),
            FunctionRead::Stored => Ok(false),
            FunctionRead::Mixed => Err(Unsupported::operation(
                expr,
                "a name that a `def` binds on some paths and an assignment on others",
            )),
        }
    }

    // Read the value that a nested function's def made.
    fn nested_value(&mut self, expr: &Expr, sig: &Signature) -> Result<Typed> {
        let own = expr
            .as_name_expr()
            .is_some_and(|name| self.defined.contains(name.id.as_str()));
        if !own {
            return Err(Unsupported::planned(
                expr,
                "reading a nested function as a value in another nested function",
            ));
        }
        // The def has no value to make until its signature asks for one, and
        // then the program emits again.
        Ok(self
            .captured(&value_key(&sig.name))
            .unwrap_or((quote!(unreachable!()), RustType::Function)))
    }

    // Make the value of a function whose def runs here, if code reads one.
    // Each run of a def makes another function.
    pub(super) fn define_value(&mut self, def: &StmtFunctionDef, sig: Signature) -> Result<()> {
        if !sig.stored {
            return Ok(());
        }
        let key = value_key(&sig.name);
        if self.returns.is_some() {
            let value = self.stored_function(sig, &def.name)?;
            return self.bind(&key, def.name.range(), value, RustType::Function);
        }
        if sig.block {
            let value = self.stored_function(sig, &def.name)?;
            let (path, _) = self.global(self.module, &key, RustType::Function);
            self.push(quote!(rt::Global::store(&#path, #value);));
        }
        Ok(())
    }

    // The item that returns the value of a module-level function. The value
    // of a def that runs once is made where code first reads it.
    pub(super) fn value_item(&mut self, sig: Signature, at: &impl Ranged) -> Result<TokenStream> {
        let id = value_id(&sig);
        let (path, _) = self.global(self.module, &value_key(&sig.name), RustType::Function);
        let value = if sig.block {
            quote!(rt::Global::get(&#path))
        } else {
            let value = self.stored_function(sig, at)?;
            quote!(rt::Global::cached(&#path, || #value))
        };
        let visibility = (self.module != 0).then(|| quote!(pub(crate)));
        Ok(quote!(#visibility fn #id() -> rt::Function { #value }))
    }

    // Make a function that takes tagged arguments and calls `sig` with them.
    // It holds the values that the function captures and those of its
    // defaults.
    pub(super) fn stored_function(
        &mut self,
        sig: Signature,
        at: &impl Ranged,
    ) -> Result<TokenStream> {
        self.stored_with(sig, at, &quote!(rt::Function::new))
    }

    // Make a class method of the class that `sig` is for, which knows its
    // class, so it takes tagged arguments without the class.
    pub(super) fn stored_class_method(
        &mut self,
        sig: Signature,
        at: &impl Ranged,
    ) -> Result<TokenStream> {
        self.stored_with(sig, at, &quote!(rt::Function::class_method))
    }

    // Make the function that `constructor` builds from the tagged arguments
    // of `sig`, as `stored_function` does.
    fn stored_with(
        &mut self,
        mut sig: Signature,
        at: &impl Ranged,
        constructor: &TokenStream,
    ) -> Result<TokenStream> {
        self.hold_functions(&mut sig);
        for capture in &sig.captures {
            if !capture.cell && !self.captures_value(capture) {
                return Err(Unsupported::operation(
                    at,
                    "a function as a value whose `def` runs before a variable or a function that it reads is bound",
                ));
            }
        }
        let mut setup = TokenStream::new();
        let mut arguments = self.capture_arguments(&mut sig, at.start())?;
        for (index, argument) in arguments.iter_mut().enumerate() {
            if let Some((_, (code, _))) = argument {
                *code = held(&mut setup, index, code);
            }
        }
        let first = sig.captures.len();
        let parameters = self.parameters(&sig, &mut setup, at.start())?;
        let class = sig.class_parameter.as_ref();
        let (bindings, values) = self.received(&sig.name, class, &parameters, at.start())?;
        for (argument, value) in arguments[first..].iter_mut().zip(values) {
            *argument = Some((at.start(), value));
        }
        let name = sig.name.clone();
        let reachable = vec![true; arguments.len()];
        let result = self.unawaited(|scope| scope.call_copy(sig, arguments, &reachable, &[]))?;
        let result = expr::boxed(result);
        Ok(quote!({
            #setup
            #constructor(#name, move |arguments| { #bindings Ok(#result) })
        }))
    }

    // Take every function that a parameter of `sig` borrows as a value.
    pub(super) fn hold_functions(&mut self, sig: &mut Signature) {
        for index in 0..sig.params.len() {
            if matches!(sig.params[index], RustType::Callable(_)) {
                self.update_signature(sig.module, &sig.name, |sig| {
                    sig.params[index] = RustType::Function;
                });
                sig.params[index] = RustType::Function;
            }
        }
    }

    // The parameters of a stored function that calls `sig`, which holds the
    // values that `setup` gives the defaults.
    fn parameters(
        &mut self,
        sig: &Signature,
        setup: &mut TokenStream,
        at: TextSize,
    ) -> Result<Vec<Parameter>> {
        let mut parameters = Vec::new();
        for index in sig.captures.len()..sig.params.len() {
            let (name, kind) = sig.names[index].clone().expect("only captures are unnamed");
            let default = match &sig.defaults[index] {
                None => None,
                Some(Fallback::Constant(value)) => Some(value.clone()),
                Some(Fallback::Called(_)) => Some(self.fallback(sig, index, at)?),
                Some(_) => {
                    let (code, ty) = self.fallback(sig, index, at)?;
                    Some((held(setup, index, &code), ty))
                }
            };
            let (ty, admitted) = sig.annotated[index].clone();
            parameters.push(Parameter {
                name,
                kind,
                ty: functions::held(ty),
                admitted,
                default,
            });
        }
        Ok(parameters)
    }

    // Make a method a function that takes tagged arguments. The first is an
    // object of `class` or of a subclass, whose copy in `copies` it calls.
    pub(super) fn stored_method(
        &mut self,
        class: &'static Class,
        mut copies: Vec<(usize, Signature)>,
        at: TextSize,
    ) -> Result<TokenStream> {
        for (_, sig) in &mut copies {
            self.hold_functions(sig);
        }
        let own = &copies[0].1;
        let name = classes::original(&own.name).to_owned();
        let mut setup = TokenStream::new();
        let mut parameters = self.parameters(own, &mut setup, at)?;
        if class.metaclass {
            parameters[0].ty = RustType::Class;
            let (bindings, mut values) = self.received(&name, None, &parameters, at)?;
            let (object, _) = values.remove(0);
            let sig = copies[0].1.clone();
            let result = self.call_method(sig, quote!(object), class.index, values, at)?;
            let result = expr::boxed(result);
            return Ok(quote!({
                #setup
                rt::Function::new(#name, move |arguments| {
                    #bindings
                    let object = #object;
                    Ok(#result)
                })
            }));
        }
        parameters[0].ty = RustType::Object(class);
        let (bindings, mut values) = self.received(&name, None, &parameters, at)?;
        let (object, _) = values.remove(0);
        let shared = copies.first().and_then(|(_, first)| {
            (first.params.first() == Some(&RustType::Object(class))
                && copies
                    .iter()
                    .all(|(_, sig)| sig.module == first.module && sig.name == first.name))
            .then(|| first.clone())
        });
        let result = if let Some(sig) = shared {
            let passed = if sig.borrowed[0] {
                quote!(object)
            } else {
                quote!(object.clone())
            };
            let arguments: Vec<_> = iter::once((passed, RustType::Object(class)))
                .chain(values)
                .map(|value| Some((at, value)))
                .collect();
            let reachable = vec![true; arguments.len()];
            let result =
                self.unawaited(|scope| scope.call_copy(sig, arguments, &reachable, &[]))?;
            (expr::boxed(result), RustType::Value)
        } else {
            self.dispatch(
                at,
                &quote!(object),
                Receivers::Class(class),
                |scope, concrete, object| {
                    let sig = copies.iter().find(|(copy, _)| *copy == concrete);
                    let sig = sig.expect("every subclass has a copy").1.clone();
                    scope.call_method(sig, object, concrete, values.clone(), at)
                },
            )?
        };
        let result = expr::boxed(result);
        Ok(quote!({
            #setup
            rt::Function::new(#name, move |arguments| {
                #bindings
                let object = #object;
                Ok(#result)
            })
        }))
    }

    // The statements that bind tagged arguments to the parameters of
    // `__init__`, `sig`, and the call of it for `object`, a new object of
    // `class`, which errors name `label`.
    pub(super) fn initialize_tagged(
        &mut self,
        mut sig: Signature,
        label: &str,
        class: usize,
        at: TextSize,
    ) -> Result<(TokenStream, TokenStream)> {
        self.hold_functions(&mut sig);
        let mut setup = TokenStream::new();
        let mut parameters = self.parameters(&sig, &mut setup, at)?;
        let object = parameters.remove(0);
        let receiver = Some((object.name, object.kind));
        let (bindings, values) = self.received(label, receiver.as_ref(), &parameters, at)?;
        let (call, _) = self.call_method(sig, quote!(object), class, values, at)?;
        Ok((quote!(#setup #bindings), call))
    }

    // Bind tagged arguments and call a metaclass's `__call__` for `class`,
    // passing `class` as its first (`cls`) argument.
    pub(super) fn meta_call_tagged(
        &mut self,
        mut sig: Signature,
        label: &str,
        class: usize,
        at: TextSize,
    ) -> Result<(TokenStream, TokenStream)> {
        self.hold_functions(&mut sig);
        let mut setup = TokenStream::new();
        let mut parameters = self.parameters(&sig, &mut setup, at)?;
        let object = parameters.remove(0);
        let receiver = Some((object.name, object.kind));
        let (bindings, values) = self.received(label, receiver.as_ref(), &parameters, at)?;
        let cls = (super::class_values::program_class(class), RustType::Class);
        let arguments = iter::once(cls).chain(values);
        let arguments: Vec<_> = arguments.map(|value| Some((at, value))).collect();
        let reachable = vec![true; arguments.len()];
        let result = self.unawaited(|scope| scope.call_copy(sig, arguments, &reachable, &[]))?;
        let call = expr::boxed(result);
        Ok((quote!(#setup #bindings), call))
    }

    // Call the method `sig` for `object`, whose class is `class`, and tag its
    // result.
    fn call_method(
        &mut self,
        sig: Signature,
        object: TokenStream,
        class: usize,
        values: Vec<Typed>,
        at: TextSize,
    ) -> Result<Typed> {
        let object_ty = if self.classes.is_metaclass(class) {
            RustType::Class
        } else {
            self.program.classes.exact(class)
        };
        let object = if sig.borrowed[0] && sig.params[0] == object_ty {
            object
        } else {
            quote!(#object.clone())
        };
        let object = (object, object_ty);
        let arguments = iter::once(object).chain(values);
        let arguments: Vec<_> = arguments.map(|value| Some((at, value))).collect();
        let reachable = vec![true; arguments.len()];
        let result = self.unawaited(|scope| scope.call_copy(sig, arguments, &reachable, &[]))?;
        Ok((expr::boxed(result), RustType::Value))
    }

    // Call the function in `sig` with the tagged arguments, whose number and
    // types only a run of the call checks. `object` is the object and its
    // class when the function is a method that binds it.
    pub(super) fn call_tagged(
        &mut self,
        mut sig: Signature,
        object: Option<(TokenStream, usize)>,
        passing: &Passing,
        at: TextSize,
    ) -> Result<Typed> {
        self.hold_functions(&mut sig);
        let name = classes::original(&sig.name).to_owned();
        let mut setup = TokenStream::new();
        let mut parameters = self.parameters(&sig, &mut setup, at)?;
        let receiver = if object.is_some() {
            let object = parameters.remove(0);
            Some((object.name, object.kind))
        } else {
            sig.class_parameter.clone()
        };
        let (bindings, values) = self.received(&name, receiver.as_ref(), &parameters, at)?;
        let (result, ty) = if let Some((object, class)) = object {
            self.call_method(sig, object, class, values, at)?
        } else {
            let arguments: Vec<_> = values.into_iter().map(|value| Some((at, value))).collect();
            let reachable = vec![true; arguments.len()];
            let result =
                self.unawaited(|scope| scope.call_copy(sig, arguments, &reachable, &[]))?;
            (expr::boxed(result), RustType::Value)
        };
        let code = match passing {
            Passing::Values { values, names } if names.is_empty() => quote!(({
                #setup
                let arguments: &mut [Value] = &mut [#(#values),*];
                #bindings
                #result
            })),
            Passing::Values { values, names } => {
                let names = names.iter().map(String::as_str);
                quote!(({
                    #setup
                    let mut passed = [#(#values),*];
                    let arguments = rt::function::Passed::new(&mut passed, &[#(#names),*]);
                    #bindings
                    #result
                }))
            }
            Passing::Merged(_) => quote!(({
                #setup
                rest.passed(|arguments| -> rt::Result<Value> {
                    #bindings
                    Ok(#result)
                })?
            })),
        };
        Ok((code, ty))
    }

    // Report whether the function being emitted holds the value of `capture`.
    fn captures_value(&self, capture: &Capture) -> bool {
        self.captured_value(&capture.id, &capture.local).is_some()
    }

    // Bind the tagged arguments of a stored function to its parameters: the
    // statements that check their number, and the value of each parameter.
    // `receiver` is the parameter before them that already has a value, which an
    // argument cannot name.
    fn received(
        &self,
        function: &str,
        receiver: Option<&(String, Kind)>,
        parameters: &[Parameter],
        at: TextSize,
    ) -> Result<(TokenStream, Vec<Typed>)> {
        // Only a positional-only parameter cannot be passed by name.
        let exact = parameters
            .iter()
            .all(|parameter| parameter.default.is_none() && parameter.kind == Kind::Positional);
        if exact {
            let ids = (0..parameters.len())
                .map(|index| format_ident!("arg{index}"))
                .collect::<Vec<_>>();
            let values = ids
                .iter()
                .zip(parameters)
                .map(|(id, parameter)| argument(quote!(#id), parameter))
                .collect::<Result<_>>()?;
            let names = parameters.iter().map(|parameter| &parameter.name);
            let bindings = quote! {
                let [#(#ids),*] = rt::function::exact(#function, [#(#names),*], arguments)?;
            };
            return Ok((bindings, values));
        }
        let leading = usize::from(receiver.is_some());
        let mut values = Vec::new();
        for (index, parameter) in (leading..).zip(parameters) {
            let slot = Literal::usize_unsuffixed(index);
            let Some(default) = &parameter.default else {
                values.push(argument(quote!(bound.required(#slot)), parameter)?);
                continue;
            };
            let passed = argument(quote!(value), parameter)?;
            let ty = match passed.1 {
                RustType::Iterable => RustType::Iterable,
                found => found.join(default.1),
            };
            let passed = self.converted(passed, ty, at)?;
            let default = self.converted(default.clone(), ty, at)?;
            let value =
                quote!(match bound.take(#slot) { Some(value) => #passed, None => #default });
            values.push((value, ty));
        }
        let declared = receiver
            .map(|(name, kind)| unpacking::bound_parameter(name, *kind, false))
            .into_iter()
            .chain(parameters.iter().map(|parameter| {
                let default = parameter.default.is_some();
                unpacking::bound_parameter(&parameter.name, parameter.kind, default)
            }));
        let passed = (0..leading + parameters.len()).map(|index| index < leading);
        let leading = Literal::usize_unsuffixed(leading);
        let bindings = quote! {
            let mut bound = rt::function::collect(#function, arguments)?
                .bind(#function, &[#(#declared),*], &[#(#passed),*], #leading)?;
        };
        Ok((bindings, values))
    }

    // Make a builtin function a value. Every read of one gives the
    // same function.
    fn stored_builtin(&mut self, function: &Expr) -> Result<Typed> {
        if let Some(runtime) = self.program.library_function(self.module, function) {
            return self.stored_library(&Operand::Expr(function), runtime);
        }
        let name = function
            .as_name_expr()
            .map(|name| name.id.as_str())
            .filter(|name| BUILTINS.contains(name));
        let Some(name) = name else {
            return Err(Unsupported::planned(
                function,
                "this builtin as a value that a variable or a container holds",
            ));
        };
        let argument = Operand::Value((quote!(arg0), RustType::Value), function.start());
        let result = expr::boxed(self.builtin(function, name, &[argument], RustType::Value)?);
        let code = quote! {
            rt::Function::builtin(#name, |arguments| {
                let arguments = rt::function::unnamed(#name, arguments)?;
                let [arg0] = rt::function::exact(#name, ["object"], arguments)?;
                Ok(#result)
            })
        };
        Ok((code, RustType::Function))
    }

    // Make a lambda a value, which holds the variables that its body reads.
    fn stored_lambda(&mut self, lambda: &ExprLambda) -> Result<Typed> {
        let parsed = &self.program.modules[self.module].parsed;
        if let Some(name) = closure::unfixed(&self.model, parsed, lambda) {
            return Err(changing(name, &format!("`{}`", name.id)));
        }
        let mut setup = TokenStream::new();
        let mut parameters = Vec::new();
        let declared = lambda
            .parameters
            .as_deref()
            .into_iter()
            .flat_map(|parameters| {
                let positional = parameters.posonlyargs.len();
                parameters
                    .iter_non_variadic_params()
                    .enumerate()
                    .map(move |(index, parameter)| {
                        let kind = if index < positional {
                            Kind::PositionalOnly
                        } else {
                            Kind::Positional
                        };
                        (index, parameter, kind)
                    })
            });
        for (index, parameter, kind) in declared {
            let ty = self.ty(parameter)?;
            let default = match parameter.default.as_deref() {
                Some(default) => {
                    let wide = boundary(ty);
                    let code = self.expected(default, wide)?;
                    Some((held(&mut setup, index, &code), wide))
                }
                None => None,
            };
            parameters.push(Parameter {
                name: parameter.name().to_string(),
                kind,
                ty,
                // A lambda's parameter has no annotation.
                admitted: None,
                default,
            });
        }
        let (bindings, values) = self.received("<lambda>", None, &parameters, lambda.start())?;
        let params = parameters
            .iter()
            .zip(&values)
            .map(|(parameter, &(_, ty))| (parameter.name.as_str(), ty))
            .collect::<Vec<_>>();
        self.generating += 1;
        let emitted = self.lambda_scope(lambda, &params, |emitter| {
            let result = emitter.expr(&lambda.body)?;
            if result.1 == RustType::Iterable {
                return Err(unstorable(lambda.body.as_ref()));
            }
            Ok(expr::boxed(result))
        });
        self.generating -= 1;
        let (result, scope) = emitted?;
        let mut param_bindings = TokenStream::new();
        for ((id, ty, mutable), value) in scope.params.into_iter().zip(values) {
            let qualifier = mutable.then(|| quote!(mut));
            let value = self.converted(value, ty, lambda.start())?;
            param_bindings.extend(quote!(let #qualifier #id: #ty = #value;));
        }
        let locals = scope.locals;
        let body = quote!(#bindings #param_bindings #locals Ok(#result));
        let holds = self.lambda_captures(lambda, &body)?;
        let code = quote!({
            #setup
            #holds
            rt::Function::new("<lambda>", move |arguments| { #body })
        });
        Ok((code, RustType::Function))
    }

    // Clone the variables that the body of a stored lambda reads.
    fn lambda_captures(&mut self, lambda: &ExprLambda, body: &TokenStream) -> Result<TokenStream> {
        let caught = self
            .caught
            .iter()
            .map(|(id, _)| id.to_string())
            .collect::<HashSet<_>>();
        let mut captured = BTreeSet::new();
        comprehensions::captures(
            self.ownership.places(body.clone())?,
            self.comprehensions.len(),
            &caught,
            &mut captured,
        );
        let mut holds = TokenStream::new();
        for name in captured {
            let id = Ident::new(&name, Span::call_site());
            if !comprehensions::is_local(&name) {
                return Err(changing(lambda, "a variable of a comprehension"));
            }
            // The lambda's own locals are gone by now.
            let Some(local) = self.locals.values().find(|local| local.id() == name) else {
                continue;
            };
            if local.ty == RustType::Iterable {
                return Err(unstorable(lambda));
            }
            let value = self.ownership.read(id.clone(), lambda.range());
            holds.extend(quote!(let #id = #value;));
        }
        Ok(holds)
    }

    // Call the function that `call`'s callee evaluates to, or return `None`
    // for a callee that names its function.
    pub(super) fn call_stored(
        &mut self,
        call: &ExprCall,
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let function = &call.func;
        if self.direct(function)? {
            return Ok(None);
        }
        if matches!(self.ty(function.as_ref()), Ok(RustType::WeakRef)) {
            let (callee, _) = self.borrowed(function)?;
            if call.arguments.is_empty() {
                return expr::checked(quote!(#callee.call()), inferred).map(Some);
            }
            let passing = self.passing(call)?;
            let callee = quote!(Value::WeakRef(#callee.clone()).function()?);
            let code = passing.evaluated(&callee);
            return expr::checked(code, inferred).map(Some);
        }
        // The caller reports a call of any other value, such as an object. A value
        // that is a function or an object has no type of its own.
        if !matches!(
            self.ty(function.as_ref()),
            Ok(RustType::Function | RustType::Value)
        ) {
            return Ok(None);
        }
        let callee = match self.borrowed(function)? {
            (code, RustType::Value) => {
                let value = (quote!(#code.clone()), RustType::Value);
                self.converted(value, RustType::Function, function.start())?
            }
            (code, _) => code,
        };
        let passing = self.passing(call)?;
        let code = passing.evaluated(&callee);
        expr::checked(code, inferred).map(Some)
    }

    // The arguments of a call of a function that a variable, a container or a
    // class holds.
    pub(super) fn passing(&mut self, call: &ExprCall) -> Result<Passing> {
        let pos = operands::positional_args(&call.arguments.args);
        let kw = operands::keyword_args(&call.arguments.keywords);
        self.check_enum_call(call, &Operand::Expr(&call.func), &pos, &kw)?;
        if unpacks(crate::hir::nodes::CallNode::from_ast(call)) {
            return self.merged(call).map(Passing::Merged);
        }
        let mut values = Vec::new();
        for arg in &call.arguments.args {
            values.push(self.tagged_value(arg)?);
        }
        let mut names = Vec::new();
        for keyword in &call.arguments.keywords {
            let name = keyword
                .arg
                .as_ref()
                .expect("a call without unpacking names its keywords");
            values.push(self.tagged_value(&keyword.value)?);
            names.push(name.to_string());
        }
        Ok(Passing::Values { values, names })
    }

    // Evaluate an argument of a function that a variable, a container or a
    // class holds, boxed as a tagged value.
    fn tagged_value(&mut self, arg: &Expr) -> Result<TokenStream> {
        let represented = analysis::unreachable(&self.model, arg.range())
            || matches!(self.ty(arg), Ok(ty) if ty != RustType::Iterable);
        if !represented {
            return Err(Unsupported::planned(
                arg,
                "passing an `Iterable` to a function that a variable or a container holds",
            ));
        }
        self.boxed(arg)
    }

    // Merge the arguments of a call that unpacks, in source order, into `rest`,
    // which the statements declare before them.
    fn merged(&mut self, call: &ExprCall) -> Result<Vec<TokenStream>> {
        // CPython evaluates the positional and starred arguments first, then
        // the keywords and `**` mappings, each group in source order. It
        // evaluates a run of named keywords before it merges their names, and
        // reads the items of a `delayed` argument last.
        let delayed = unpacking::delayed(crate::hir::nodes::CallNode::from_ast(call));
        let mut statements = Vec::new();
        for arg in &call.arguments.args {
            statements.push(if let Expr::Starred(starred) = arg {
                let iterable = self.starred(&Operand::Expr(&starred.value))?;
                if delayed.is_some() {
                    quote!(let starred = #iterable;)
                } else {
                    quote!(rest.extend(#iterable)?;)
                }
            } else {
                let value = self.tagged_value(arg)?;
                quote!(rest.push(#value);)
            });
        }
        let mut names = Vec::new();
        for (index, keyword) in call.arguments.keywords.iter().enumerate() {
            if let Some(name) = &keyword.arg {
                let name = name.as_str();
                let id = format_ident!("named{index}");
                let value = self.tagged_value(&keyword.value)?;
                statements.push(quote!(let #id = #value;));
                names.push(quote!(rest.keyword(#name, #id)?;));
            } else {
                statements.append(&mut names);
                statements.push(
                    self.string_mapping(crate::hir::nodes::ExprNode::from_ast(&keyword.value))?,
                );
            }
        }
        statements.append(&mut names);
        statements.extend(delayed.map(|_| quote!(rest.extend(starred)?;)));
        Ok(statements)
    }

    // Read a value for a parameter that borrows a function or a class, which
    // calls it with `args`: the statements that read it, and the call.
    pub(super) fn borrowed_value(
        &mut self,
        function: &Expr,
        args: Vec<Typed>,
        returns: RustType,
    ) -> Result<(TokenStream, Typed)> {
        if args.len() > 1 && self.may_hold_enum(&Operand::Expr(function)) {
            return Err(Unsupported::planned(function, enums::HELD_CALL));
        }
        let code = match self.expr(function)? {
            (code, RustType::Function | RustType::Class) => code,
            value @ (_, RustType::Value) => {
                self.converted(value, RustType::Function, function.start())?
            }
            _ => return Err(Unsupported::planned(function, "a `key` that may be `None`")),
        };
        let id = format_ident!("h{}", function.start().to_u32());
        let args = args.into_iter().map(expr::boxed);
        let called = expr::checked(quote!(#id.call(&mut [#(#args),*])?), boundary(returns))?;
        Ok((quote!(let #id = #code;), called))
    }
}

// Unbox an argument for `parameter`. A caller can pass any value through
// `Callable[..., R]`.
fn argument(code: TokenStream, parameter: &Parameter) -> Result<Typed> {
    expr::conforming(code, parameter.ty, parameter.admitted.as_ref())
}

// Bind `code` to a name that a stored function holds, and return the code
// that reads it in a call.
fn held(setup: &mut TokenStream, index: usize, code: &TokenStream) -> TokenStream {
    let id = format_ident!("k{index}");
    setup.extend(quote!(let #id = #code;));
    quote!(#id.clone())
}

pub(super) fn check_storable(sig: &Signature, at: &impl Ranged) -> Result<()> {
    let first = sig.captures.len();
    let iterable =
        sig.returns == RustType::Iterable || sig.params[..first].contains(&RustType::Iterable);
    if iterable {
        Err(unstorable(at))
    } else {
        Ok(())
    }
}

fn unstorable(at: &impl Ranged) -> anyhow::Error {
    Unsupported::planned(
        at,
        "a function that reads or returns an `Iterable` as a value that a variable or a container holds",
    )
}

fn changing(at: &impl Ranged, name: &str) -> anyhow::Error {
    Unsupported::planned(
        at,
        format!(
            "a lambda that a variable or a container holds and that reads {name}, which may change before the lambda runs"
        ),
    )
}

fn value_id(sig: &Signature) -> Ident {
    format_ident!("f{}_value", sig.index)
}

// The module state that holds a function's value, under a name that no Python
// name can spell.
pub(super) fn value_key(function: &str) -> String {
    format!("the function `{function}`")
}
