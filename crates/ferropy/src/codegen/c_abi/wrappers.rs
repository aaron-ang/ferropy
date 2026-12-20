use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};

use super::signatures::{Function, Scalar};

pub(super) fn function(function: &Function) -> TokenStream {
    let name = Ident::new(&function.symbol, Span::call_site());
    let inner = Ident::new_raw(&function.definition.name, Span::call_site());
    let parameters: Vec<_> = (0..function.parameters.len())
        .map(|index| format_ident!("argument{index}"))
        .collect();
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
            unsafe { invoke(result, error, || #call) }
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
