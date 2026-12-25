use std::collections::HashSet;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};

use super::signatures::{Function, Scalar};
use crate::codegen::library;

pub(super) fn function(function: &Function) -> TokenStream {
    let name = Ident::new(&function.symbol, Span::call_site());
    let inner = Ident::new_raw(&function.definition.name, Span::call_site());
    let parameters = parameters(function);
    let types = function.parameters.iter().map(|scalar| scalar.ty());
    let values = parameters
        .iter()
        .zip(&function.parameters)
        .map(|(name, scalar)| match scalar {
            Scalar::Float => quote!(super::rt::PyNumber::Float(#name)),
            Scalar::Bool => quote!(#name),
        });
    let returns = function.returns.ty();
    let call = quote!(super::#inner(#(#values),*).map_err(Failure::Python));
    let call = match function.returns {
        Scalar::Bool => call,
        Scalar::Float => quote! {
            #call.and_then(|value| match value {
                super::rt::PyNumber::Float(value) => Ok(value),
                super::rt::PyNumber::Int(_) => Err(Failure::Conversion(
                    "the C ABI requires a float result; Python returned int"
                )),
                super::rt::PyNumber::Bool(_) => Err(Failure::Conversion(
                    "the C ABI requires a float result; Python returned bool"
                )),
                super::rt::PyNumber::Complex(_) => Err(Failure::Conversion(
                    "the C ABI requires a float result; Python returned complex"
                )),
            })
        },
    };
    let doc = format!(
        " Call the selected Python function `{}`.",
        function.definition.name
    );
    let documentation = library::documentation(function.definition);
    let doc = format!(
        "{doc} {}",
        documentation
            .lines()
            .take_while(|line| !line.trim().is_empty())
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>()
            .join(" ")
    )
    .replace("*/", "* /")
    .replace("/*", "/ *");
    quote! {
        #[doc = #doc]
        ///
        /// # Safety
        ///
        /// Non-null result and error pointers must address writable, aligned
        /// storage. Error buffer/capacity fields must be initialized. A
        /// nonzero capacity requires a buffer with that many writable bytes.
        /// Result, descriptor and buffer regions must not overlap one another.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn #name(
            #(#parameters: #types,)*
            result: *mut #returns,
            error: *mut AbiError,
        ) -> u32 {
            unsafe { self::invoke(result, error, || #call) }
        }
    }
}

impl Scalar {
    fn ty(self) -> TokenStream {
        match self {
            Self::Float => quote!(f64),
            Self::Bool => quote!(bool),
        }
    }
}

fn parameters(function: &Function) -> Vec<Ident> {
    let mut taken = HashSet::from(["result".to_owned(), "error".to_owned()]);
    function
        .definition
        .parameters
        .iter_non_variadic_params()
        .enumerate()
        .map(|(index, parameter)| {
            let original = parameter.name().as_str();
            // C reserves leading underscores; cbindgen uses trailing underscores to escape keywords.
            let mut base = original.trim_matches('_').to_owned();
            while base.contains("__") {
                base = base.replace("__", "_");
            }
            if matches!(
                base.as_str(),
                "self"
                    | "Self"
                    | "super"
                    | "crate"
                    | "restrict"
                    | "and_eq"
                    | "bitand"
                    | "bitor"
                    | "compl"
                    | "not_eq"
                    | "or_eq"
                    | "xor"
                    | "xor_eq"
            ) {
                base.push('2');
            }
            if !base.starts_with(|c: char| c.is_ascii_alphabetic())
                || !base.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                base = format!("parameter{index}");
            }
            if base.chars().any(|c| c.is_ascii_uppercase()) {
                base.insert_str(0, "py_");
            }
            let mut name = base.clone();
            let mut suffix = 2;
            while !taken.insert(name.clone()) {
                name = format!("{base}{suffix}");
                suffix += 1;
            }
            format_ident!("r#{}", name)
        })
        .collect()
}
