//! Emit a Rust program linked with `ferropy-runtime` from HIR.

mod arguments;
mod asyncio;
mod attributes;
mod builtin_methods;
mod bytes;
mod callables;
mod calls;
mod captures;
mod class_hooks;
mod class_values;
mod classes;
mod collections;
mod comparisons;
mod comprehensions;
mod containers;
mod conversions;
mod coroutines;
mod dataclasses;
mod declarations;
mod decorators;
mod defaults;
mod dispatch;
mod enums;
mod exceptions;
mod expr;
mod finals;
mod fstring;
mod functions;
mod generators;
mod imports;
mod invocation;
mod items;
mod iterables;
mod iteration;
mod lazy;
mod library;
mod loops;
mod module;
mod operands;
mod operators;
mod ordering;
mod patterns;
mod projection;
mod protocols;
mod recovery;
mod resolve_view;
mod scope;
mod sequence;
mod sets;
mod state;
mod stdlib;
mod stmt;
mod stored;
mod strings;
mod unpacking;
mod unwind;

use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fmt,
    rc::Rc,
};

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

pub use ferropy_hir::Crate;
use ferropy_hir::decl::HirProgram;
use ferropy_hir::dunder::Dunder;
use ferropy_hir::frontend::Frontend;
use ferropy_hir::metadata::ProgramMeta;
use ferropy_hir::ops::HirPythonVersion;
use ferropy_hir::ownership::Operations;
use ferropy_hir::span::{Span, Spanned};
use ferropy_hir::syntax::SyntaxArena;

use self::module::{declare_globals, emit_module, identifiers, reads_functions, runtime_imports};
use self::state::{Emitter, Shared, Signature};

/// A statement the emitter cannot translate, for a reason the strict gate
/// cannot see: the types of its operands or the names bound before it.
#[derive(Debug)]
pub struct Unsupported {
    /// Byte span of the rejected Python construct in its source module.
    pub range: Span,
    /// Stable diagnostic code (`unsupported-operation` or `possibly-unbound`).
    pub code: &'static str,
    /// Human-readable description of the unsupported construct.
    pub construct: ferropy_hir::Unsupported,
}

impl Unsupported {
    // Recorded by `checked`, with a message in the strict gate's form.
    fn operation(node: &impl Spanned, construct: impl Into<String>) -> anyhow::Error {
        Self::error(node, "unsupported-operation", construct, false)
    }

    fn planned(node: &impl Spanned, construct: impl Into<String>) -> anyhow::Error {
        Self::error(node, "unsupported-operation", construct, true)
    }

    // Reading a name that some path does not bind.
    fn unbound(node: &impl Spanned, construct: impl Into<String>) -> anyhow::Error {
        Self::error(node, "possibly-unbound", construct, false)
    }

    fn error(
        node: &impl Spanned,
        code: &'static str,
        construct: impl Into<String>,
        planned: bool,
    ) -> anyhow::Error {
        anyhow::Error::new(Self {
            range: node.range(),
            code,
            construct: ferropy_hir::Unsupported::new(construct, planned),
        })
    }
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.construct.message())
    }
}

impl Error for Unsupported {}

/// A value or call that does not fit the type or function it is used with.
/// ty rules this out, except in a method that a class inherits.
#[derive(Debug)]
struct Mismatch(String);

impl Mismatch {
    fn error(message: String) -> anyhow::Error {
        anyhow::Error::new(Self(message))
    }
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for Mismatch {}

/// Output of emitting a program's HIR into Rust tokens plus diagnostics.
pub struct Emission {
    /// Generated Rust token stream for the entire crate.
    pub code: TokenStream,
    /// Per-module statements rejected during emission, as `(module_index, error)`.
    pub rejected: Vec<(usize, Unsupported)>,
    /// Per-module spans whose errors are silenced by an earlier rejection.
    pub silenced: Vec<(usize, Span)>,
}

/// Render emitted tokens after ownership rewriting and format them with `prettyplease`.
///
/// # Errors
///
/// Returns an error if ownership rendering fails or the emitted tokens do not
/// parse as a valid Rust file.
pub fn pretty(code: TokenStream) -> Result<String> {
    let code = Operations::render(code)?;
    let file = syn::parse2::<syn::File>(code)?;
    Ok(prettyplease::unparse(&file))
}

// Declare the release whose behavior the program follows.
fn release(version: HirPythonVersion) -> TokenStream {
    let major = version.major;
    let minor = version.minor;
    let release = format_ident!("V{major}_{minor}");
    quote!(const PYTHON: rt::Python = rt::Python::#release;)
}

/// Emit a Rust crate from lowered HIR, metadata, syntax arena, and frontend queries.
///
/// # Errors
///
/// Returns an error if an internal emission invariant fails.
pub fn emit(
    frontend: &dyn Frontend,
    program: &ProgramMeta,
    hir: &HirProgram,
    syntax: &SyntaxArena,
    gated: Vec<Vec<Span>>,
    kind: Crate,
) -> Result<Emission> {
    let classes = &program.classes;
    let python_version = program.python_version;
    let mut shared = Shared::new(program, classes, gated, kind);
    for index in 0..hir.modules.len() {
        let mut emitter = Emitter::new(
            frontend,
            program,
            index,
            classes,
            syntax,
            &mut shared,
            HashMap::new(),
        );
        let hir_module = &hir.modules[index];
        if !hir_module.cyclic {
            emitter.find_constants(hir_module);
        }
        emitter.declare_all(hir, index)?;
        let functions = Rc::unwrap_or_clone(emitter.functions);
        Rc::make_mut(&mut shared.signatures).push(functions);
    }
    // Re-emit after widening storage or signatures, or demoting constants.
    // Each transition moves up a finite lattice, so retries terminate.
    let emitted = loop {
        shared.retry = false;
        shared.unshared = Rc::default();
        let mut emitted = Vec::new();
        for index in 0..hir.modules.len() {
            emitted.push(emit_module(
                frontend,
                program,
                index,
                classes,
                hir,
                syntax,
                &mut shared,
            )?);
        }
        // A function that code reads from a value can stand for an object.
        if shared.called.is_empty() && emitted.iter().any(|module| reads_functions(&module.items)) {
            let callable = (0..classes.entries.len())
                .filter(|&class| classes.defined(class, Dunder::Call).is_some());
            shared.called.extend(callable);
            shared.retry |= !shared.called.is_empty();
        }
        if !shared.retry {
            break emitted;
        }
    };
    let mut rejected = Vec::new();
    // A function whose signature the gate rejected, as it rejects a
    // `*args` parameter, failed with an error; its body is still checked.
    let mut silenced: Vec<_> = shared
        .undeclared
        .iter()
        .filter(|(module, name)| !shared.gated[*module].contains(name))
        .copied()
        .collect();
    let mut bodies = Vec::new();
    for (index, module) in emitted.into_iter().enumerate() {
        rejected.extend(module.rejected.into_iter().map(|r| (index, r)));
        silenced.extend(module.silenced.into_iter().map(|range| (index, range)));
        let constants = finals::declare_constants(&shared, index);
        let globals = declare_globals(&shared, index);
        let items = module.items;
        let body = quote!(#constants #globals #items);
        let used = identifiers(&body);
        bodies.push((body, used));
    }
    let mut code = classes::define(program, classes, hir, &shared)?;
    if kind.is_library() {
        code.extend(library::root(program, hir, &shared.signatures[0]));
    }
    assemble_modules(
        program,
        python_version,
        kind.is_library(),
        bodies,
        &mut code,
    );
    Ok(Emission {
        code,
        rejected,
        silenced,
    })
}

fn assemble_modules(
    program: &ProgramMeta,
    python_version: HirPythonVersion,
    library: bool,
    bodies: Vec<(TokenStream, HashSet<String>)>,
    code: &mut TokenStream,
) {
    let uses_python = bodies.iter().any(|(_, used)| used.contains("PYTHON"));
    // Operations whose results changed between releases read this constant.
    // A library's root holds only public items, so its entry module keeps it.
    let python = uses_python.then(|| release(python_version));
    for (index, (body, used)) in bodies.into_iter().enumerate() {
        let imports = runtime_imports(&used);
        if index == 0 && !library {
            code.extend(quote!(#imports #python #body));
        } else {
            let python = if index == 0 {
                python.as_ref().map(|python| quote!(pub(crate) #python))
            } else if used.contains("PYTHON") {
                let root = if library {
                    quote!(crate::m0)
                } else {
                    quote!(crate)
                };
                Some(quote! { use #root::PYTHON; })
            } else {
                None
            };
            let name = format!(" `{}`", program.modules[index].name);
            let module = format_ident!("m{index}");
            code.extend(quote! {
                #[doc = #name]
                mod #module {
                    #imports
                    #python
                    #body
                }
            });
        }
    }
}
