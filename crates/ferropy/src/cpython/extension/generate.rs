use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_db::source;
use ruff_python_ast::{Stmt, StmtFunctionDef};
use ruff_text_size::Ranged as _;

use super::source as embedded;
use crate::{
    cpython::{Emitted, Reference, function::Code, global_ident},
    exports,
    program::Program,
};

#[derive(Default)]
struct Emitter {
    references: Vec<Reference>,
    bodies: [Vec<TokenStream>; 3],
    globals: BTreeSet<String>,
    wrappers: Vec<TokenStream>,
}

pub(super) fn emit(program: &Program, functions: Emitted) -> Result<(String, Vec<Reference>)> {
    let mut emitter = Emitter::default();
    for ((module, offset), code) in functions {
        if module != 0 {
            continue;
        }
        let def = program.modules[0]
            .parsed
            .suite()
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::FunctionDef(def) if def.name.start() == offset => Some(def),
                _ => None,
            })
            .context("internal error: a native extension function has no definition")?;
        emitter.function(program, def, code)?;
    }
    let source = embedded::embedded(program);
    emitter.finish(&program.modules[0].name, &source)
}

impl Emitter {
    fn function(&mut self, program: &Program, def: &StmtFunctionDef, code: Code) -> Result<()> {
        let index = self.references.len();
        let places = &code.places;
        let count = code.sites.len();
        for (optimize, bodies) in self.bodies.iter_mut().enumerate() {
            let path = format!("sites/{optimize}/{index}");
            bodies.push(code.body.clone());
            bodies.push(quote!(static #places: [Site; #count] = include!(#path);));
        }
        self.globals.extend(code.globals);
        let name = def.name.as_str();
        let entry = code.entry;
        let selected = exports::selected(program, def);
        let paths: Vec<_> = (0..3)
            .map(|optimize| format!("references/{optimize}/{index}"))
            .collect();
        let references = paths.iter().map(|path| quote!(include_bytes!(#path)));
        self.wrappers.push(quote! {
            let original = globals.get_item(#name)?.ok_or_else(|| pyo3::exceptions::PyImportError::new_err(concat!("missing function ", #name)))?;
            let references: [&[u8]; 3] = [#(#references),*];
            let entries: [extension::Entry; 3] = [o0::#entry, o1::#entry, o2::#entry];
            // SAFETY: the entry implements this compiler-owned reference for the target interpreter.
            let wrapped = unsafe { extension::wrap(&original, references[optimize], entries[optimize]) }?;
            globals.set_item(#name, &wrapped)?;
            if #selected { module.add(#name, wrapped)?; }
        });
        let model = &program.modules[0].model;
        let line = source::line_index(model.db(), model.file())
            .line_index(def.start())
            .get();
        self.references.push(Reference {
            module: 0,
            qualname: def.name.to_string(),
            line: u32::try_from(line)?,
            sites: code.sites,
        });
        Ok(())
    }

    fn finish(self, name: &str, source: &TokenStream) -> Result<(String, Vec<Reference>)> {
        let Self {
            bodies,
            globals,
            wrappers,
            references,
        } = self;
        let modules = bodies.into_iter().enumerate().map(|(index, bodies)| {
            let name = format_ident!("o{index}");
            let globals = globals.iter().map(|name| {
                let ident = global_ident(name);
                quote!(static #ident: Global = Global::new(#name);)
            });
            quote!(mod #name { use super::*; #(#globals)* #(#bodies)* })
        });
        let code = quote! {
            use ferropy_cpython::{Float, Flow, Global, Int, Site, classes, entry::{self, Frame}, errors, eval, extension, list, object, supers};
            use pyo3::{Bound, PyAny, PyResult, Python, ffi, intern, types::{PyAnyMethods as _, PyBool, PyBytes, PyDict, PyDictMethods as _, PyList, PyModule, PyModuleMethods as _, PySet, PyString, PyTuple}};
            #(#modules)*
            #[pyo3::pymodule(name = #name)]
            fn module_init(module: &Bound<'_, PyModule>) -> PyResult<()> {
                let py = module.py();
                let expected: (u8, u8, u16, &str, u16) = include!("version.rs");
                if !py.import("sys")?.getattr("version_info")?.eq(expected)? {
                    return Err(pyo3::exceptions::PyImportError::new_err("this extension targets another CPython build; rebuild it for the current interpreter"));
                }
                let globals = module.dict().copy()?;
                let optimize = py.import("sys")?.getattr("flags")?.getattr("optimize")?.extract::<usize>()?.min(2);
                #source
                #(#wrappers)*
                if let Some(doc) = globals.get_item("__doc__")? { module.add("__doc__", doc)?; }
                Ok(())
            }
        };
        let file = syn::parse2(code).context("internal error: invalid native extension Rust")?;
        Ok((prettyplease::unparse(&file), references))
    }
}
