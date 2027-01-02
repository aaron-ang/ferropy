use std::collections::{HashMap, HashSet};

use anyhow::Result;
use proc_macro2::{Ident, TokenStream, TokenTree};
use quote::{format_ident, quote};

use super::{Crate, Emitter, Shared, Unsupported, declarations};
use ferropy_hir::decl::{HirClass, HirFunction, HirProgram};
use ferropy_hir::frontend::Frontend;
use ferropy_hir::metadata::{ClassTable, ProgramMeta};
use ferropy_hir::span::Span;
use ferropy_hir::syntax::SyntaxArena;

pub(super) struct Emitted {
    pub(super) items: TokenStream,
    pub(super) rejected: Vec<Unsupported>,
    pub(super) silenced: Vec<Span>,
}

pub(super) fn emit_module(
    frontend: &dyn Frontend,
    program: &ProgramMeta,
    index: usize,
    classes: &ClassTable,
    hir: &HirProgram,
    syntax: &SyntaxArena,
    shared: &mut Shared,
) -> Result<Emitted> {
    let functions = shared.signatures[index].clone();
    let root = index == 0 && shared.kind == Crate::Binary;
    let library = index == 0 && !root;
    let mut emitter = Emitter::new(frontend, program, index, classes, syntax, shared, functions);
    let hir_module = &hir.modules[index];
    let suite = &hir_module.reachable;
    if !hir_module.cyclic {
        emitter.find_early_bindings(hir_module);
    }
    let mut items = TokenStream::new();
    let mut class_cursor = 0;
    let mut fn_cursor = 0;
    for stmt_index in 0..suite.len() {
        while let Some(&class_index) = hir_module.classes.get(class_cursor)
            && hir.classes[class_index].stmt_index == Some(stmt_index)
        {
            items.extend(emit_class(&mut emitter, &hir.classes[class_index])?);
            class_cursor += 1;
        }
        while let Some(hir_fn) = hir_module.functions.get(fn_cursor)
            && hir_fn.stmt_index == Some(stmt_index)
        {
            items.extend(emit_functions(
                &mut emitter,
                hir_fn,
                &hir_fn.key,
                &HashMap::new(),
            )?);
            fn_cursor += 1;
        }
    }
    for &class_index in &hir_module.local_classes {
        items.extend(emit_class(&mut emitter, &hir.classes[class_index])?);
    }
    items.extend(emitter.scope(|scope| {
        let hir_body = &hir_module.body;
        let body = scope.capture(|scope| {
            for &stmt_id in &hir_body.block(hir_body.entry()).stmts {
                scope.checked(hir_body, stmt_id)?;
            }
            Ok(())
        })?;
        let body = scope.finish_body(&[], &[], &body)?;
        Ok(if root {
            quote! {
                fn run() -> rt::Result<()> {
                    #body
                    Ok(())
                }
            }
        } else {
            // Python runs a module's code on first import only. Code that
            // raised reruns on the next import, in an empty namespace.
            quote! {
                thread_local! { pub(crate) static MODULE: rt::Module = const { rt::Module::new() }; }
                pub(crate) fn run() -> rt::Result<()> {
                    if !rt::Module::start(&MODULE) {
                        return Ok(());
                    }
                    let result = body();
                    if result.is_err() {
                        rt::Module::fail(&MODULE);
                        reset();
                    }
                    result
                }
                fn body() -> rt::Result<()> {
                    #body
                    rt::Module::finish(&MODULE);
                    Ok(())
                }
            }
        })
    })?);
    if library {
        items.extend(quote! {
            pub(crate) fn enter() -> rt::Result<()> {
                static OWNER: rt::Owner = rt::Owner::new();
                OWNER.enter()?;
                run()
            }
        });
        // A redefined function shares a signature that need not match its defaults.
        if emitter.shared.kind == Crate::CLibrary && !emitter.shared.rejected() {
            items.extend(emitter.c_abi_defaults(hir)?);
        }
    }
    if root {
        // Libraries leave the global allocator to the program linking them.
        items.extend(quote! {
            #[global_allocator]
            static ALLOCATOR: rt::Allocator = rt::Allocator;
            fn main() -> std::process::ExitCode {
                rt::stdio::run(PYTHON, run)
            }
        });
    }
    Ok(Emitted {
        items,
        rejected: emitter.rejected,
        silenced: emitter.silenced,
    })
}

// Emit the methods, generated hooks and runtime helpers of one class.
fn emit_class(emitter: &mut Emitter, hir_class: &HirClass) -> Result<TokenStream> {
    let owner = hir_class.index;
    let mut items = TokenStream::new();
    for method in &hir_class.methods {
        items.extend(emitter.in_class(owner, owner, |emitter| {
            emit_functions(emitter, method, &method.key, &HashMap::new())
        })?);
        items.extend(emitter.inherited(owner, method, &method.key)?);
    }
    items.extend(emitter.generated(owner)?);
    items.extend(emitter.scope(|scope| Ok(scope.members_function(owner)))?);
    if emitter.shared.constructed.contains(&owner) {
        items.extend(emitter.scope(|scope| scope.constructor(owner))?);
    }
    if emitter.shared.mappings.contains(&owner) {
        items.extend(emitter.scope(|scope| scope.merger(owner))?);
    }
    Ok(items)
}

// Emit a function and the functions nested in it. Their bodies call by name
// the functions of their own scope and of the scopes around them, which
// `visible` holds by name.
pub(super) fn emit_functions(
    emitter: &mut Emitter,
    hir_fn: &HirFunction,
    key: &str,
    visible: &HashMap<String, String>,
) -> Result<TokenStream> {
    let nested = hir_fn
        .nested
        .iter()
        .map(|nested| (nested, declarations::nested_key(key, &nested.name)))
        .collect::<Vec<_>>();
    let mut inner = visible.clone();
    inner.extend(
        nested
            .iter()
            .map(|(nested, key)| (nested.name.clone(), key.clone())),
    );
    emitter.nested.clone_from(&inner);
    emitter.defined = nested
        .iter()
        .map(|(nested, _)| nested.name.clone())
        .collect();
    let mut items = emit_function(emitter, hir_fn, key)?;
    emitter.nested.clear();
    emitter.defined.clear();
    for (nested, key) in &nested {
        items.extend(emit_functions(emitter, nested, key, &inner)?);
    }
    Ok(items)
}

// Emit a function and any wide copy of it, or only check the body of one
// that did not declare.
fn emit_function(emitter: &mut Emitter, hir_fn: &HirFunction, key: &str) -> Result<TokenStream> {
    let def = emitter.syntax.function_def(hir_fn.def);
    let range = (emitter.module, def.name_range());
    if !emitter.functions.contains_key(key) || emitter.shared.undeclared.contains(&range) {
        emitter.scope(|scope| scope.check_body(hir_fn))?;
        return Ok(TokenStream::new());
    }
    let mut items = emitter.scope(|scope| scope.function(hir_fn, key))?;
    if emitter.functions[key].needs_wide {
        items.extend(emitter.scope(|scope| scope.wide_function(hir_fn, key))?);
    }
    let sig = &emitter.functions[key];
    if sig.stored && key == def.name() {
        let sig = sig.clone();
        items.extend(emitter.scope(|scope| scope.value_item(sig.clone(), &def.name_range()))?);
    }
    Ok(items)
}

// A module whose code runs on import also gets `reset`, which unbinds every
// name.
pub(super) fn declare_globals(shared: &Shared, index: usize) -> TokenStream {
    let mut globals = shared
        .globals
        .iter()
        .filter(|((module, _), _)| *module == index)
        .map(|((_, name), (slot, ty))| (*slot, name, *ty))
        .collect::<Vec<_>>();
    globals.sort_by_key(|(slot, _, _)| *slot);
    let ids: Vec<_> = globals
        .iter()
        .map(|(slot, _, _)| format_ident!("G{slot}"))
        .collect();
    let nested = index != 0 || shared.kind.is_library();
    let visibility = nested.then(|| quote!(pub(crate)));
    let statics = globals.iter().zip(&ids).map(|((_, name, ty), id)| {
        let name = format!(" {name}");
        // The macro recurses for each declaration in it, up to a limit.
        quote! {
            thread_local! {
                #[doc = #name]
                #visibility static #id: rt::Global<#ty> = const { rt::Global::new() };
            }
        }
    });
    let reset = nested.then(|| {
        quote! {
            fn reset() {
                #(rt::Global::clear(&#ids);)*
            }
        }
    });
    quote!(#(#statics)* #reset)
}

pub(super) fn runtime_imports(used: &HashSet<String>) -> TokenStream {
    let items = [
        "Complex64",
        "Op",
        "PyBytes",
        "PyDict",
        "PyFrozenSet",
        "PyInt",
        "PyList",
        "PyNumber",
        "PySet",
        "PySlice",
        "PyTuple",
        "Source",
        "Truth",
        "TryTruth",
        "Value",
    ]
    .into_iter()
    .filter(|item| used.contains(*item))
    .map(|item| Ident::new(item, proc_macro2::Span::call_site()));
    quote!(use ferropy_runtime::{self as rt #(, #items)*};)
}

/// Report whether `code` reads a function from a tagged value, with
/// `value.function()` or `Value::function`, or tests for one with
/// `value.callable()`.
pub(super) fn reads_functions(code: &TokenStream) -> bool {
    let trees: Vec<_> = code.clone().into_iter().collect();
    let named = |index: usize, name: &str| matches!(&trees[index], TokenTree::Ident(ident) if ident == name);
    let punct = |index: usize, symbol: char| matches!(&trees[index], TokenTree::Punct(punct) if punct.as_char() == symbol);
    (0..trees.len()).any(|index| match &trees[index] {
        TokenTree::Group(group) => reads_functions(&group.stream()),
        TokenTree::Ident(ident) if ident == "function" || ident == "callable" => {
            let method = index >= 1
                && punct(index - 1, '.')
                && matches!(trees.get(index + 1), Some(TokenTree::Group(_)));
            let path = index >= 3 && punct(index - 1, ':') && named(index - 3, "Value");
            method || path
        }
        _ => false,
    })
}

// String literals are single tokens, so Python text such as "Open" cannot
// add an unused runtime import.
pub(super) fn identifiers(code: &TokenStream) -> HashSet<String> {
    fn collect(code: TokenStream, found: &mut HashSet<String>) {
        for tree in code {
            match tree {
                TokenTree::Ident(ident) => {
                    found.insert(ident.to_string());
                }
                TokenTree::Group(group) => collect(group.stream(), found),
                TokenTree::Punct(_) | TokenTree::Literal(_) => {}
            }
        }
    }
    let mut found = HashSet::new();
    collect(code.clone(), &mut found);
    found
}
