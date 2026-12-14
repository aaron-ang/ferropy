//! The public items of a library crate: one wrapper per function the module
//! exports, and an entry point that runs the module's code.
//!
//! The crate root holds only these items and `pub use ferropy_runtime as
//! rt`. The module itself is `m0`, so the wrappers, which live in Rust's
//! value namespace, cannot clash with the root's modules and `rt`, which live
//! in the type namespace. Wrappers are the only way into the library, which
//! leaves one place to check arguments once Python code can call in.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;
use ruff_db::source;
use ruff_python_ast::{Stmt, StmtFunctionDef};
use ruff_text_size::{Ranged, TextRange};

use super::{Signature, Unsupported};
use crate::analysis;
use crate::db::TranspilerDb;
use crate::program::Program;
use crate::rust_type::RustType;
use crate::syntax;

/// The crate root of a library: the runtime, a wrapper per exported
/// function and `__import__`, with the functions it cannot export.
pub(super) fn root(
    program: &Program,
    db: &TranspilerDb,
    signatures: &HashMap<String, Signature>,
) -> (TokenStream, Vec<Unsupported>) {
    let module = &program.modules[0];
    let source = source::source_text(db, module.model.file());
    let mut wrappers = TokenStream::new();
    let mut rejected = Vec::new();
    let mut seen = HashSet::new();
    // Python's last definition of a name wins, and its signature is the one
    // the emitter declared.
    let defs: Vec<&StmtFunctionDef> = module
        .parsed
        .suite()
        .iter()
        .filter(|stmt| !analysis::unreachable(&module.model, stmt.range()))
        .filter_map(|stmt| match stmt {
            Stmt::FunctionDef(def) => Some(def),
            _ => None,
        })
        .collect();
    for def in defs.iter().rev() {
        let name = def.name.as_str();
        if name.starts_with('_') || !seen.insert(name) {
            continue;
        }
        let Some(signature) = signatures.get(name) else {
            continue;
        };
        let Some(id) = rust_name(name) else {
            rejected.push(Unsupported {
                range: def.name.range(),
                code: "unsupported-syntax",
                construct: syntax::Unsupported::new(
                    format!("a library function named `{name}`"),
                    false,
                ),
            });
            continue;
        };
        let item = wrapper(def, &id, signature, &source.as_str()[header(def)]);
        wrappers = quote!(#item #wrappers);
    }
    let doc = format!(
        " Run the module's code, as `import {}` does the first time. Each \
         function runs it first if it has not run.",
        module.name
    );
    let code = quote! {
        pub use ferropy_runtime as rt;
        #wrappers
        #[doc = #doc]
        ///
        /// # Errors
        ///
        /// Returns the exception the module's code raised.
        pub fn __import__() -> rt::Result<()> {
            m0::enter()
        }
    };
    (code, rejected)
}

/// The definition's header, from `def` to the end of its return annotation.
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
    let params: Vec<Ident> = def
        .parameters
        .iter_non_variadic_params()
        .map(|param| parameter(param.name().as_str(), &mut taken))
        .collect();
    let types = signature.params.iter().map(qualified);
    let returns = qualified(&signature.returns);
    let inner = &signature.id;
    quote! {
        #[doc = #doc]
        ///
        /// Every argument must satisfy its Python annotation. Arguments with
        /// a default in Python are required here.
        ///
        /// # Errors
        ///
        /// Returns the exception the function, or the module's code on the
        /// first call, raised.
        pub fn #id(#(#params: #types),*) -> rt::Result<#returns> {
            m0::enter()?;
            m0::#inner(#(#params),*)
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

/// A parameter's Rust name, unique among the function's parameters.
/// Parameter names are not part of a Rust function's interface, so a name
/// Rust cannot spell takes a trailing underscore.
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
fn qualified(ty: &RustType) -> TokenStream {
    match ty {
        RustType::Bool => quote!(bool),
        RustType::F64 => quote!(f64),
        RustType::String => quote!(::std::string::String),
        RustType::None => quote!(()),
        RustType::Optional(inner) => {
            let inner = qualified(inner);
            quote!(::std::option::Option<#inner>)
        }
        other => quote!(rt::#other),
    }
}
