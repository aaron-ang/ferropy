//! Emit the names of the standard library modules that the runtime provides.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, StmtImportFrom};
use ruff_text_size::{Ranged, TextRange};

use super::{
    Emitter, Unsupported,
    calls::specialized,
    expr::{self, Typed},
    imports, iterables,
    operands::Operand,
    unpacking,
};
use crate::analysis::{self, dunder::Dunder};
use crate::hir::{ops::HirPythonVersion, resolve::types as resolve_types};
use crate::library::{self, Conversion, Function, Item, Kind, Parameter};
use crate::rust_type::RustType;

// The runtime item at `path`, relative to `rt`.
fn runtime_path(path: &str) -> TokenStream {
    path.parse().expect("a runtime path is a token sequence")
}

// The value of a constant that the runtime provides, with its representation.
// An `int` constant is an `i64` in the runtime.
pub(super) fn constant(ty: RustType, path: &str, call: bool) -> Typed {
    let path = runtime_path(path);
    let value = if call {
        quote!(rt::#path()?)
    } else {
        quote!(rt::#path)
    };
    if ty == RustType::Int {
        (quote!(rt::PyInt::from(#value)), ty)
    } else {
        (value, ty)
    }
}

// An argument of a call of a library function, in the order the call writes
// it, with the parameter that it takes.
pub(super) struct Given<'e> {
    param: usize,
    operand: Operand<'e>,
}

// An argument once it is evaluated: a value that a conversion reads, or the
// source of an iterable, which the runtime reads when it binds the argument.
enum Arg {
    Value(Typed),
    Source(TokenStream),
    // An optional argument of a function value, which is `Option<Value>` in
    // the code that binds the call's arguments.
    Optional(TokenStream),
    // The positional arguments of a variadic parameter of a function value.
    Items(TokenStream),
}

// Report whether a conversion can run user code, or raise, when the code
// converts the argument. A static value that the runtime reads without a
// method is not observable.
fn observable(conversion: Conversion, ty: RustType) -> bool {
    match conversion {
        Conversion::Value | Conversion::Deferred => false,
        Conversion::Real => ty != RustType::F64,
        Conversion::Whole | Conversion::Integer => ty != RustType::Int,
        Conversion::Iterable | Conversion::Rounded => true,
    }
}

// The representation of a parameter in the runtime's signature.
fn kind(kind: Kind) -> TokenStream {
    match kind {
        Kind::PositionalOnly => quote!(PositionalOnly),
        Kind::Positional => quote!(Positional),
        Kind::KeywordOnly => quote!(KeywordOnly),
        Kind::Rest => quote!(Variadic),
    }
}

// The name of the temporary that holds the argument at `index`. Python
// locals are `v` followed by a slot, so this name is unique.
fn temporary(index: usize) -> proc_macro2::Ident {
    format_ident!("argument{index}")
}

fn is_prod(function: &Function) -> bool {
    function.module == "math" && function.name == "prod"
}

// Reject `callee`, which reads a function that is not a value.
fn unread(callee: &Expr, function: &Function) -> anyhow::Error {
    Unsupported::operation(callee, format!("`{}` as a value", function.name))
}

// The result of a call as ty infers it, for a function whose result depends on
// its arguments.
fn returned(called: Typed, inferred: RustType) -> Result<Typed> {
    if called.1 == RustType::Value {
        specialized(called, inferred)
    } else {
        Ok(called)
    }
}

impl Emitter<'_, '_> {
    // Emit a call of a function that the runtime provides, guarded by the
    // module that the call reads through. A call that unpacks its arguments
    // binds them as a function value does.
    pub(super) fn library_function_call(
        &mut self,
        call: &ExprCall,
        function: &Function,
        inferred: RustType,
    ) -> Result<Typed> {
        if let Some(operation) = function.operation {
            let guard = self.library_guard(&call.func)?;
            let pos = super::operands::positional_args(&call.arguments.args);
            let kw = super::operands::keyword_args(&call.arguments.keywords);
            let called = self.asyncio_call(call, &pos, &kw, operation, inferred)?;
            return Ok(imports::guarded(guard, called));
        }
        if unpacking::unpacks(call) {
            let (stored, _) = self.stored_library(&call.func, function)?;
            let passing = self.passing(call)?;
            let called = expr::unbox(passing.evaluated(&stored), function.returns)?;
            return returned(called, inferred);
        }
        let guard = self.library_guard(&call.func)?;
        let called = if is_prod(function) {
            let pos = super::operands::positional_args(&call.arguments.args);
            let kw = super::operands::keyword_args(&call.arguments.keywords);
            let kinds = resolve_types::fold_kinds(&self.resolve(), call);
            let python = self.python_type(call);
            self.fold(call, &pos, &kw, kinds, &python, &iterables::PROD)?
        } else {
            let givens = self.matched(call, function)?;
            self.library_invoke(function, &givens)?
        };
        let called = returned(called, inferred)?;
        Ok(imports::guarded(guard, called))
    }

    // Return the checks that a read of `function` runs first if the runtime
    // provides it: that the imports it goes through have bound their names.
    pub(super) fn library_guard(&mut self, function: &Expr) -> Result<Option<TokenStream>> {
        if self
            .program
            .library_function(self.module, function)
            .is_none()
        {
            return Ok(None);
        }
        match function {
            Expr::Name(name) if !analysis::builtin(&self.model, function, &name.id) => {
                self.guard(name)
            }
            Expr::Attribute(attr) => {
                let checks = self.attribute_checks(attr)?;
                Ok((!checks.is_empty()).then_some(checks))
            }
            _ => Ok(None),
        }
    }

    // Reject a function value that multiplies its items, in a program that
    // defines multiplication. The items have no known type, and the runtime
    // cannot call the operator methods of an object.
    fn check_multiplies(&self, function: &Function, range: TextRange) -> Result<()> {
        let multiplies = function.module == "math" && matches!(function.name, "prod" | "sumprod");
        if multiplies && (self.defines(Dunder::Mul) || self.defines(Dunder::RMul)) {
            return Err(Unsupported::operation(
                &range,
                format!(
                    "`math.{}` as a function value in a program that defines `__mul__` or `__rmul__`",
                    function.name
                ),
            ));
        }
        Ok(())
    }

    // Match the arguments of a call to the parameters of `function`, in the
    // order the call writes them.
    fn matched<'e>(&self, call: &'e ExprCall, function: &Function) -> Result<Vec<Given<'e>>> {
        let at = call.start();
        let mut givens = Vec::new();
        for (index, arg) in call.arguments.args.iter().enumerate() {
            let Some(param) = function.position(index) else {
                bail!("{}: `{}` arguments", self.location(at), function.name)
            };
            givens.push(Given {
                param,
                operand: Operand::Expr(arg),
            });
        }
        for keyword in &call.arguments.keywords {
            let name = keyword.arg.as_deref();
            let param = function.parameters.iter().position(|parameter| {
                Some(parameter.name) == name
                    && matches!(parameter.kind, Kind::Positional | Kind::KeywordOnly)
            });
            let Some(param) =
                param.filter(|param| givens.iter().all(|given| given.param != *param))
            else {
                bail!(
                    "{}: `{}` keyword arguments",
                    self.location(at),
                    function.name
                )
            };
            givens.push(Given {
                param,
                operand: Operand::Expr(&keyword.value),
            });
        }
        Ok(givens)
    }

    // Emit a call of a function that the runtime provides, from arguments that
    // are already evaluated. Each argument is converted by its parameter.
    pub(super) fn library_call(
        &mut self,
        callee: &Expr,
        function: &Function,
        args: Vec<Operand>,
    ) -> Result<Typed> {
        if function.operation.is_some() {
            return Err(unread(callee, function));
        }
        self.check_multiplies(function, callee.range())?;
        let mut givens = Vec::with_capacity(args.len());
        for (index, operand) in args.into_iter().enumerate() {
            let Some(param) = function.position(index) else {
                bail!(
                    "{}: `{}` arguments",
                    self.location(callee.start()),
                    function.name
                );
            };
            givens.push(Given { param, operand });
        }
        self.library_invoke(function, &givens)
    }

    // Emit the call of `function` with `givens`. Python evaluates the arguments
    // in the order the call writes them, and then the callee converts them in
    // the order of its parameters. The arguments go to temporaries when that
    // order differs and a conversion can run code or raise.
    fn library_invoke(&mut self, function: &Function, givens: &[Given]) -> Result<Typed> {
        let params: Vec<usize> = givens.iter().map(|given| given.param).collect();
        let sorted = params.windows(2).all(|pair| pair[0] <= pair[1]);
        let mut temporaries = false;
        if givens.len() > 1 {
            for given in givens {
                let conversion = function.parameters[given.param].conversion;
                let ty = self.operand_type(&given.operand)?;
                temporaries |= observable(conversion, ty);
            }
            temporaries |= !sorted;
        }
        let mut statements = Vec::new();
        let mut args = Vec::with_capacity(givens.len());
        for (index, given) in givens.iter().enumerate() {
            let iterable = function.parameters[given.param].conversion == Conversion::Iterable;
            let name = temporary(index);
            let arg = match (&given.operand, iterable, temporaries) {
                (Operand::Expr(expr), true, true) => {
                    let (value, source) = self.iterable_source(expr, &name, false)?;
                    statements.push(quote!(let #name = #value;));
                    Arg::Source(source)
                }
                (operand, true, _) => Arg::Source(self.source_operand(operand)?),
                (operand, false, true) => {
                    let (code, ty) = self.value_operand(operand)?;
                    statements.push(quote!(let #name = #code;));
                    Arg::Value((quote!(#name), ty))
                }
                (operand, false, false) => Arg::Value(self.value_operand(operand)?),
            };
            args.push(arg);
        }
        if function.parameters[0].conversion == Conversion::Rounded {
            return Ok(rounded(function, &args[0]));
        }
        let path = runtime_path(function.path);
        let mut passed = Vec::with_capacity(function.parameters.len());
        for (index, parameter) in function.parameters.iter().enumerate() {
            if parameter.kind == Kind::Rest {
                let items = givens
                    .iter()
                    .zip(&args)
                    .filter(|(given, _)| given.param == index)
                    .map(|(_, arg)| owned(parameter.conversion, arg))
                    .collect::<Result<Vec<_>>>()?;
                passed.push(quote!(&[#(#items),*]));
                continue;
            }
            let given = givens.iter().position(|given| given.param == index);
            match given {
                Some(position) => passed.push(argument(parameter, &args[position])?),
                None if parameter.required => {
                    bail!(
                        "internal error: `{}` without `{}`",
                        function.name,
                        parameter.name
                    )
                }
                None => passed.push(quote!(None)),
            }
        }
        if function.python {
            passed.push(quote!(PYTHON));
        }
        let call = quote!(rt::#path(#(#passed),*)?);
        let call = if statements.is_empty() {
            call
        } else {
            quote!({ #(#statements)* #call })
        };
        Ok((call, function.returns))
    }

    // Make a function that the runtime provides a value, which takes tagged
    // arguments, as a function value of the program does.
    pub(super) fn stored_library(&mut self, callee: &Expr, function: &Function) -> Result<Typed> {
        if function.operation.is_some() {
            return Err(unread(callee, function));
        }
        self.check_multiplies(function, callee.range())?;
        let guard = self.library_guard(callee)?;
        let (module, name) = (function.module, function.name);
        let python = self.python();
        let available = |parameter: &&Parameter| HirPythonVersion::from(parameter.since) <= python;
        let count = function.parameters.iter().filter(available).count();
        let declared = function
            .parameters
            .iter()
            .filter(available)
            .map(|parameter| {
                let (name, kind, required) =
                    (parameter.name, kind(parameter.kind), parameter.required);
                quote!(rt::arguments::Parameter::new(#name, rt::arguments::Kind::#kind, #required))
            });
        let given = vec![quote!(false); count];
        let mut bindings = Vec::new();
        let mut passed = Vec::with_capacity(count);
        for (index, parameter) in function.parameters.iter().enumerate() {
            // The parameters of later releases come last.
            if !available(&parameter) {
                passed.push(quote!(None));
                continue;
            }
            let ident = temporary(index);
            let arg = match parameter.kind {
                Kind::Rest => {
                    bindings.push(quote!(let #ident = bound.variadic(#index);));
                    Arg::Items(quote!(#ident))
                }
                _ if parameter.required => {
                    bindings.push(quote!(let #ident = bound.required(#index);));
                    Arg::Value((quote!(#ident), RustType::Value))
                }
                _ => {
                    bindings.push(quote!(let #ident = bound.take(#index);));
                    Arg::Optional(quote!(#ident))
                }
            };
            passed.push(stored_argument(parameter, &arg)?);
        }
        if function.python {
            passed.push(quote!(PYTHON));
        }
        let call = if function.parameters[0].conversion == Conversion::Rounded {
            let ident = temporary(0);
            rounded(function, &Arg::Value((quote!(#ident), RustType::Value))).0
        } else {
            let path = runtime_path(function.path);
            quote!(rt::#path(#(#passed),*)?)
        };
        let result = if function.returns == RustType::None {
            quote!({ #call; Value::None })
        } else {
            expr::boxed((call, function.returns))
        };
        let code = quote! {
            rt::Function::library(#module, #name, |arguments| {
                let mut bound = rt::function::collect(#name, arguments)?
                    .bind(#name, &[#(#declared),*], &[#(#given),*], 0)?;
                #(#bindings)*
                Ok(#result)
            })
        };
        Ok(imports::guarded(guard, (code, RustType::Function)))
    }

    // Bind the names that `from module import` takes from the runtime. A
    // constant is a value of the module; a function has no runtime value, and
    // calls reach it by path. A name the runtime lacks is rejected already.
    pub(super) fn library_import(&mut self, import: &StmtImportFrom, module: &str) -> Result<()> {
        for alias in &import.names {
            let name = alias.asname.as_ref().unwrap_or(&alias.name);
            match library::item(module, &alias.name) {
                Some(Item::Constant { ty, path, call }) => {
                    let (value, ty) = constant(*ty, path, *call);
                    self.bind(name.as_str(), name.range(), value, ty)?;
                }
                Some(Item::Function(_) | Item::Module | Item::Annotation | Item::ClassSyntax) => {
                    self.bind_import(name.as_str());
                }
                None => {}
            }
        }
        Ok(())
    }
}

// The argument that a call passes for `parameter`, once evaluated: the value
// that the runtime takes, with an optional argument as `Some` or `None`.
fn argument(parameter: &Parameter, arg: &Arg) -> Result<TokenStream> {
    let typed = match arg {
        Arg::Value(typed) => typed,
        Arg::Source(source) => return Ok(source.clone()),
        Arg::Optional(_) | Arg::Items(_) => {
            bail!("internal error: `{}` argument", parameter.name)
        }
    };
    let (code, ty) = typed;
    let value = match parameter.conversion {
        Conversion::Value => expr::boxed(typed.clone()),
        Conversion::Real => real(typed),
        Conversion::Whole if !parameter.required => return Ok(optional_whole(typed)),
        Conversion::Whole => {
            let whole = whole(typed);
            quote!(&#whole)
        }
        Conversion::Integer => match ty {
            RustType::Int => quote!(&#code),
            RustType::Bool => quote!(&rt::conversion::Real::whole(&#code)?),
            _ => {
                let boxed = expr::boxed(typed.clone());
                quote!(&rt::conversion::exact_int(&#boxed)?)
            }
        },
        Conversion::Deferred => {
            let reader = reader(typed);
            if parameter.required {
                quote!(&#reader)
            } else {
                return Ok(quote!(Some(&#reader)));
            }
        }
        Conversion::Iterable => bail!("internal error: `{}` iterable argument", parameter.name),
        Conversion::Rounded => bail!("internal error: a rounding argument"),
    };
    Ok(if parameter.required {
        value
    } else {
        quote!(Some(#value))
    })
}

// The argument of a function value for `parameter`, which the binding of its
// call evaluates as `arg`: an optional argument is an `Option<Value>`, and a
// variadic one a list of values.
fn stored_argument(parameter: &Parameter, arg: &Arg) -> Result<TokenStream> {
    Ok(match (parameter.conversion, arg) {
        (_, Arg::Items(items)) => {
            let converted = match parameter.conversion {
                Conversion::Real => quote! {
                    #items.iter().map(rt::conversion::Real::real).collect::<rt::Result<Vec<f64>>>()?
                },
                Conversion::Whole => quote! {
                    #items.iter().map(rt::conversion::Real::whole).collect::<rt::Result<Vec<rt::PyInt>>>()?
                },
                _ => bail!("internal error: `{}` variadic argument", parameter.name),
            };
            quote!(&#converted)
        }
        (Conversion::Iterable, Arg::Value((code, _))) => {
            quote!(rt::Source::from(rt::Iterable::object(#code)))
        }
        (Conversion::Value, Arg::Optional(name)) => name.clone(),
        (Conversion::Real, Arg::Optional(name)) => {
            quote!(#name.as_ref().map(rt::conversion::Real::real).transpose()?)
        }
        (Conversion::Whole, Arg::Optional(name)) => {
            quote!(rt::conversion::optional_whole(#name.as_ref())?.as_ref())
        }
        (Conversion::Deferred, Arg::Optional(name)) => {
            quote!(#name.as_ref().map(|value| value as &dyn rt::conversion::Real))
        }
        // A rounding function reads the bound value itself.
        (Conversion::Rounded, Arg::Value((code, _))) => quote!(#code),
        (_, Arg::Value(_)) => argument(parameter, arg)?,
        _ => bail!(
            "internal error: `{}` function value argument",
            parameter.name
        ),
    })
}

// The value of a typed argument that the runtime reads as a number. An object
// of the program is boxed, since its class does not implement the runtime's
// `Real`.
fn reader((code, ty): &Typed) -> TokenStream {
    match ty {
        RustType::Bool | RustType::Int | RustType::F64 | RustType::Number | RustType::Value => {
            quote!(#code)
        }
        _ => expr::boxed((code.clone(), *ty)),
    }
}

// The `f64` of a typed argument.
fn real(typed: &Typed) -> TokenStream {
    if typed.1 == RustType::F64 {
        let code = &typed.0;
        quote!(#code)
    } else {
        let reader = reader(typed);
        quote!(rt::conversion::Real::real(&#reader)?)
    }
}

// The `PyInt` of a typed argument.
fn whole(typed: &Typed) -> TokenStream {
    if typed.1 == RustType::Int {
        let code = &typed.0;
        quote!(#code)
    } else {
        let reader = reader(typed);
        quote!(rt::conversion::Real::whole(&#reader)?)
    }
}

// The optional whole number of a typed argument, which `None` or a missing
// argument leaves out.
fn optional_whole((code, ty): &Typed) -> TokenStream {
    match ty {
        RustType::None => quote!(None),
        RustType::Int => quote!(Some(&#code)),
        _ => {
            let boxed = expr::boxed((code.clone(), *ty));
            quote!(rt::conversion::optional_whole(Some(&#boxed))?.as_ref())
        }
    }
}

// The owned value of a variadic argument, which a call passes as a slice.
fn owned(conversion: Conversion, arg: &Arg) -> Result<TokenStream> {
    let Arg::Value(typed) = arg else {
        bail!("internal error: a variadic library argument");
    };
    Ok(match conversion {
        Conversion::Real => real(typed),
        Conversion::Whole => whole(typed),
        _ => bail!("internal error: a variadic library argument of this type"),
    })
}

// The call of a rounding function, which is an integer for a number and the
// result of the object's method for any other value.
fn rounded(function: &Function, arg: &Arg) -> Typed {
    let path = function.path;
    let Arg::Value((code, ty)) = arg else {
        unreachable!("a rounding function takes an evaluated value");
    };
    if matches!(
        ty,
        RustType::Bool | RustType::Int | RustType::F64 | RustType::Number
    ) {
        let number = expr::convert((code.clone(), *ty), RustType::Number)
            .expect("a number converts to a number");
        let path = runtime_path(path);
        return (quote!(rt::#path(#number)?), RustType::Int);
    }
    let path = runtime_path(&format!("{path}_value"));
    let boxed = expr::boxed((code.clone(), *ty));
    (quote!(rt::#path(&#boxed)?), RustType::Value)
}
