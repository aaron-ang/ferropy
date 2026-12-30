//! Emit the names of the standard library modules that the runtime provides.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, StmtImportFrom};
use ruff_text_size::Ranged;

use super::{
    Emitter,
    expr::{self, Typed},
    imports,
    operands::Operand,
};
use crate::rust_type::RustType;
use crate::{
    analysis,
    library::{self, Conversion, Function},
};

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

impl Emitter<'_, '_> {
    // Emit a call of a function that the runtime provides, guarded by the
    // module that the call reads through.
    pub(super) fn library_function_call(
        &mut self,
        call: &ExprCall,
        function: &Function,
    ) -> Result<Typed> {
        self.check_no_keywords(call)?;
        let guard = self.library_guard(&call.func)?;
        let args = call
            .arguments
            .args
            .iter()
            .map(Operand::Expr)
            .collect::<Vec<_>>();
        let called = self.library_call(&call.func, function, &args)?;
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

    // Emit a call of a function that the runtime provides. Each argument is
    // converted by its parameter, and a missing optional one is `None`.
    pub(super) fn library_call(
        &mut self,
        callee: &Expr,
        function: &Function,
        args: &[Operand],
    ) -> Result<Typed> {
        if args.len() > function.parameters.len() {
            bail!(
                "{}: `{}` arguments",
                self.location(callee.start()),
                function.name
            );
        }
        let mut values = Vec::with_capacity(function.parameters.len());
        for (index, conversion) in function.parameters.iter().enumerate() {
            let Some(arg) = args.get(index) else {
                values.push(quote!(None));
                continue;
            };
            let value = match conversion {
                Conversion::Value => self.boxed_operand(arg)?,
            };
            values.push(quote!(Some(#value)));
        }
        let path = runtime_path(function.path);
        Ok((quote!(rt::#path(#(#values),*)?), function.returns))
    }

    // Make a function that the runtime provides a value, which takes tagged
    // arguments, as a function value of the program does.
    pub(super) fn stored_library(&mut self, callee: &Expr, function: &Function) -> Result<Typed> {
        let guard = self.library_guard(callee)?;
        let name = function.name;
        let count = function.parameters.len();
        let arguments = (0..count)
            .map(|index| format_ident!("arg{index}"))
            .collect::<Vec<_>>();
        let path = runtime_path(function.path);
        let call = quote!(rt::#path(#(#arguments),*)?);
        let result = if function.returns == RustType::None {
            quote!({ #call; Value::None })
        } else {
            expr::boxed((call, function.returns))
        };
        let code = quote! {
            rt::Function::builtin(#name, |arguments| {
                let [#(#arguments),*] = rt::function::optional::<#count>(#name, arguments)?;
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
                Some(library::Item::Constant { ty, path, call }) => {
                    let (value, ty) = constant(*ty, path, *call);
                    self.bind(name.as_str(), name.range(), value, ty)?;
                }
                Some(library::Item::Function(_)) => self.bind_import(name.as_str()),
                None => {}
            }
        }
        Ok(())
    }
}
