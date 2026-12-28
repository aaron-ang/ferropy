use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_db::source;
use ruff_python_ast::{Stmt, StmtClassDef, StmtFunctionDef};
use ruff_text_size::{Ranged as _, TextSize};
use ty_python_semantic::SemanticModel;

use super::source as embedded;
use crate::{
    cpython::{self, Emitted, Reference, function::Code, global_ident},
    exports,
    program::Program,
    units,
};

#[derive(Default)]
struct Emitter {
    references: Vec<Reference>,
    bodies: [Vec<TokenStream>; 3],
    globals: BTreeSet<String>,
    wrappers: Vec<TokenStream>,
    exports: Vec<String>,
    classes: Vec<String>,
    // Each function's `def` line and index, which the module's decorators bind.
    lines: Vec<(usize, usize)>,
}

pub(super) fn emit(program: &Program, functions: Emitted) -> Result<(String, Vec<Reference>)> {
    let mut emitter = Emitter::default();
    for ((module, offset), code) in functions {
        if module != 0 {
            continue;
        }
        let (def, class) = definition(program, offset)?;
        emitter.function(program, def, class, code)?;
    }
    for stmt in program.modules[0].parsed.suite() {
        if let Stmt::ClassDef(class) = stmt
            && exports::selected_class(program, class)
            && !emitter
                .classes
                .iter()
                .any(|name| name == class.name.as_str())
        {
            emitter.classes.push(class.name.to_string());
        }
    }
    let source = embedded::embedded(program, &emitter.lines);
    emitter.finish(&program.modules[0].name, &source)
}

// The line of the `def` keyword, which Python records as the definition's
// line. Only whitespace and backslash-newlines can stand between the keyword
// and the name, so the last `def` before the name is the keyword.
fn keyword_line(model: &SemanticModel, def: &StmtFunctionDef) -> Result<usize> {
    let text = source::source_text(model.db(), model.file());
    let keyword = text[..usize::from(def.name.start())]
        .rfind("def")
        .context("internal error: a native extension function has no `def` keyword")?;
    Ok(source::line_index(model.db(), model.file())
        .line_index(TextSize::try_from(keyword)?)
        .get())
}

// The function or method that starts at `offset`, with its class if it is a
// method.
fn definition<'a>(
    program: &'a Program,
    offset: TextSize,
) -> Result<(&'a StmtFunctionDef, Option<&'a StmtClassDef>)> {
    program.modules[0]
        .parsed
        .suite()
        .iter()
        .find_map(|stmt| match stmt {
            Stmt::FunctionDef(def) if def.name.start() == offset => Some((def, None)),
            Stmt::ClassDef(class) => units::methods(class)
                .find(|def| def.name.start() == offset)
                .map(|def| (def, Some(class))),
            _ => None,
        })
        .context("internal error: a native extension function has no definition")
}

impl Emitter {
    fn function(
        &mut self,
        program: &Program,
        def: &StmtFunctionDef,
        class: Option<&StmtClassDef>,
        code: Code,
    ) -> Result<()> {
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
        if class.is_none() && exports::selected(program, def) {
            self.exports.push(name.to_owned());
        }
        let paths: Vec<_> = (0..3)
            .map(|optimize| format!("references/{optimize}/{index}"))
            .collect();
        let references = paths.iter().map(|path| quote!(include_bytes!(#path)));
        self.wrappers.push(quote! {
            #index => {
                let references: [&[u8]; 3] = [#(#references),*];
                let entries: [extension::Entry; 3] = [o0::#entry, o1::#entry, o2::#entry];
                // SAFETY: the entry implements this compiler-owned reference for the target interpreter.
                unsafe { extension::wrap(function, references[optimize], entries[optimize]) }
            }
        });
        let model = &program.modules[0].model;
        let line = source::line_index(model.db(), model.file())
            .line_index(def.start())
            .get();
        self.lines.push((keyword_line(model, def)?, index));
        let qualname = match class {
            Some(class) => format!("{}.{}", class.name, def.name),
            None => def.name.to_string(),
        };
        self.references.push(Reference {
            module: 0,
            qualname,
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
            exports,
            classes,
            references,
            ..
        } = self;
        let function_count = exports.len();
        let class_count = classes.len();
        let modules = bodies.into_iter().enumerate().map(|(index, bodies)| {
            let name = format_ident!("o{index}");
            let globals = globals.iter().map(|name| {
                let ident = global_ident(name);
                quote!(static #ident: Global = Global::new(#name);)
            });
            quote!(mod #name { use super::*; #(#globals)* #(#bodies)* })
        });
        let imports = cpython::runtime_imports();
        let code = quote! {
            #imports
            use ferropy_cpython::extension;
            use pyo3::{Py, types::{PyCFunction, PyModule, PyModuleMethods as _, PyStringMethods as _}};
            #(#modules)*
            fn native(optimize: usize, index: usize, function: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
                match index {
                    #(#wrappers)*
                    _ => unreachable!("each binding names a compiled function"),
                }
            }
            #[pyo3::pymodule(name = #name)]
            fn module_init(module: &Bound<'_, PyModule>) -> PyResult<()> {
                let py = module.py();
                let expected: (u8, u8, u16, &str, u16) = include!("version.rs");
                if !py.import("sys")?.getattr("version_info")?.eq(expected)? {
                    return Err(pyo3::exceptions::PyImportError::new_err("this extension targets another CPython build; rebuild it for the current interpreter"));
                }
                let optimize = py.import("sys")?.getattr("flags")?.getattr("optimize")?.extract::<usize>()?.min(2);
                let name = module.name()?;
                let private = PyModule::new(py, name.to_str()?)?;
                for (key, value) in module.dict() {
                    if !key.eq("__doc__")? {
                        private.dict().set_item(key, value)?;
                    }
                }
                let modules = py.import("sys")?.getattr("modules")?;
                modules.set_item(&name, &private)?;
                let outcome = (|| -> PyResult<()> {
                    let globals = private.dict();
                    #source
                    Ok(())
                })();
                if modules.get_item(&name).is_ok_and(|current| current.is(&private)) {
                    modules.set_item(&name, module)?;
                }
                outcome?;
                let globals = private.dict();
                let functions: [&str; #function_count] = [#(#exports),*];
                for name in functions {
                    let function = globals.get_item(name)?.ok_or_else(|| pyo3::exceptions::PyImportError::new_err(format!("missing function {name}")))?;
                    module.add(name, function)?;
                }
                let classes: [&str; #class_count] = [#(#classes),*];
                for name in classes {
                    if let Some(class) = globals.get_item(name)? {
                        module.add(name, class)?;
                    }
                }
                module.setattr("__doc__", globals.get_item("__doc__")?)?;
                Ok(())
            }
        };
        let file = syn::parse2(code).context("internal error: invalid native extension Rust")?;
        Ok((prettyplease::unparse(&file), references))
    }
}
