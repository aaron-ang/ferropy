//! A library crate's root: a wrapper per exported function, `__import__` and
//! `rt`.
//!
//! The module itself is `m0`. Wrappers live in the value namespace, so they
//! cannot clash with `m0` and `rt` in the type namespace. Wrappers are the
//! only way in, which leaves one place to check arguments once Python code
//! can call in.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;
use ruff_db::source;
use ruff_python_ast::{Expr, Stmt, StmtFunctionDef};
use ruff_python_trivia::textwrap;
use ruff_text_size::{Ranged, TextRange};

use super::{Signature, functions};
use crate::db::TranspilerDb;
use crate::exports;
use crate::program::Program;
use crate::rust_type::RustType;

mod docs;

/// The library's root items. The strict gate rejects the functions Rust
/// cannot name.
pub(super) fn root(
    program: &Program,
    db: &TranspilerDb,
    signatures: &HashMap<String, Signature>,
) -> TokenStream {
    let module = &program.modules[0];
    let source = source::source_text(db, module.model.file());
    let mut wrappers = TokenStream::new();
    for def in exports::functions(program) {
        let name = def.name.as_str();
        let (Some(signature), Some(id)) = (signatures.get(name), rust_name(name)) else {
            continue;
        };
        wrappers.extend(wrapper(def, &id, signature, &source.as_str()[header(def)]));
    }
    let doc = format!(
        " Run the module's code, as `import {}` does the first time. Each \
         function runs it first if it has not run.",
        module.name
    );
    quote! {
        pub use ferropy_runtime as rt;
        #wrappers
        #[doc = #doc]
        ///
        /// # Errors
        ///
        /// Returns the exception the module's code raised.
        pub fn __import__() -> Result<(), rt::Error> {
            Ok(m0::enter()?)
        }
    }
}

fn header(def: &StmtFunctionDef) -> Range<usize> {
    let end = def
        .returns
        .as_deref()
        .map_or(def.parameters.end(), Ranged::end);
    TextRange::new(def.start(), end).to_std_range()
}

fn wrapper(def: &StmtFunctionDef, id: &Ident, signature: &Signature, header: &str) -> TokenStream {
    let header = header.split_whitespace().collect::<Vec<_>>().join(" ");
    let doc = format!(" `{header}`");
    let mut taken = HashSet::new();
    let params: Vec<Ident> = functions::parameters(def)
        .map(|param| parameter(param.name.as_str(), &mut taken))
        .collect();
    let wide = signature
        .params
        .iter()
        .map(|&ty| functions::boundary(ty))
        .collect::<Vec<_>>();
    let types = wide.iter().map(|ty| match ty {
        RustType::String => quote!(impl ::std::convert::Into<::std::string::String>),
        _ => qualified(ty),
    });
    let conversions = params
        .iter()
        .zip(&wide)
        .filter(|(_, ty)| **ty == RustType::String)
        .map(|(param, _)| quote!(let #param = #param.into();));
    let documentation = docs::python_blocks(&documentation(def));
    let documentation = (!documentation.is_empty()).then(|| {
        let lines = documentation.lines().map(|line| format!(" {line}"));
        quote!(#[doc = ""] #(#[doc = #lines])*)
    });
    let returns = qualified(&functions::boundary(signature.returns));
    let inner = signature.id();
    // Only `int` parameters narrow, to `PyInt`. An argument that is not an
    // exact `int` goes to the copy that takes every number. Optional parameters
    // also admit `None`. Check all arguments before consuming any of them.
    let mut narrowed = Vec::new();
    let mut patterns = Vec::new();
    let mut bindings = TokenStream::new();
    for ((param, ty), wide) in params.iter().zip(&signature.params).zip(&wide) {
        if ty == wide {
            continue;
        }
        narrowed.push(param);
        if matches!(ty, RustType::Optional(_)) {
            patterns
                .push(quote!(#param @ (None | ::std::option::Option::Some(rt::PyNumber::Int(_)))));
            bindings.extend(quote! {
                let #param = #param.map(rt::PyNumber::integer).transpose()?;
            });
        } else {
            patterns.push(quote!(rt::PyNumber::Int(#param)));
        }
    }
    // The public interface keeps the annotation's full range of values.
    let arguments = params
        .iter()
        .zip(&signature.borrowed)
        .map(|(param, &borrowed)| {
            if borrowed {
                quote!(&#param)
            } else {
                quote!(#param)
            }
        })
        .collect::<Vec<_>>();
    let call = quote!(m0::#inner(#(#arguments),*));
    let exact = match signature.returns {
        RustType::Int => quote!(#call.map(rt::PyNumber::from)),
        RustType::Optional(RustType::Int) => quote!(#call.map(|v| v.map(rt::PyNumber::from))),
        _ => call,
    };
    let call = if narrowed.is_empty() {
        exact
    } else {
        let outer = functions::wide_id(signature);
        quote! {
            match (#(#narrowed,)*) {
                (#(#patterns,)*) => {
                    #bindings
                    #exact
                }
                (#(#narrowed,)*) => m0::#outer(#(#arguments),*),
            }
        }
    };
    quote! {
        #[doc = #doc]
        #documentation
        ///
        /// Every argument must satisfy its Python annotation. Arguments with
        /// a default in Python are required here.
        ///
        /// # Errors
        ///
        /// Returns the exception the function, or the module's code on the
        /// first call, raised.
        pub fn #id(#(#params: #types),*) -> Result<#returns, rt::Error> {
            m0::enter()?;
            #(#conversions)*
            Ok(#call?)
        }
    }
}

/// The Rust name of a Python name: the name itself, or a raw identifier for
/// a Rust keyword. Rust cannot spell `_`, `self`, `super`, `crate` or `Self`.
fn rust_name(name: &str) -> Option<Ident> {
    if matches!(name, "_" | "self" | "super" | "crate" | "Self") {
        return None;
    }
    // syn accepts `gen`, which edition 2024 reserves.
    match syn::parse_str::<Ident>(name) {
        Ok(id) if name != "gen" => Some(id),
        _ => Some(Ident::new_raw(name, Span::call_site())),
    }
}

/// A parameter's Rust name, unique in the function. Parameter names are not
/// part of a Rust function's interface, so an unspellable name takes
/// trailing underscores.
fn parameter(name: &str, taken: &mut HashSet<String>) -> Ident {
    let mut name = name.to_owned();
    while rust_name(&name).is_none() || taken.contains(&name) {
        name.push('_');
    }
    let id = rust_name(&name).expect("the loop leaves a name Rust can spell");
    taken.insert(name);
    id
}

/// A type named from the crate root, which imports nothing from the runtime.
pub(super) fn qualified(ty: &RustType) -> TokenStream {
    match ty {
        RustType::Bool => quote!(bool),
        RustType::F64 => quote!(f64),
        RustType::String => quote!(::std::string::String),
        RustType::None => quote!(()),
        RustType::Optional(inner) => {
            let inner = qualified(inner);
            quote!(::std::option::Option<#inner>)
        }
        RustType::Callable(callable) => {
            let params = callable.params.iter().map(qualified);
            let returns = qualified(&callable.returns);
            quote!(&(impl Fn(#(#params),*) -> rt::Result<#returns> + ?Sized))
        }
        RustType::Function => quote!(rt::Function),
        RustType::Generator => quote!(rt::Generator),
        RustType::Coroutine => quote!(rt::Coroutine),
        RustType::AsyncGenerator => quote!(rt::AsyncGenerator),
        RustType::Future => quote!(rt::asyncio::Future),
        RustType::WeakRef => quote!(rt::WeakRef),
        RustType::Iterable => quote!(rt::Iterable),
        other => quote!(rt::#other),
    }
}

pub(super) fn documentation(def: &StmtFunctionDef) -> String {
    match def.body.first() {
        Some(Stmt::Expr(stmt)) => match stmt.value.as_ref() {
            Expr::StringLiteral(string) => {
                let text = string.value.to_str();
                let (summary, body) = text.split_once('\n').unwrap_or((text, ""));
                format!("{}\n{}", summary.trim(), textwrap::dedent(body))
                    .trim()
                    .to_owned()
            }
            _ => String::new(),
        },
        _ => String::new(),
    }
}
