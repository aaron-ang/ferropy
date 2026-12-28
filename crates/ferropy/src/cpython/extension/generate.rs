use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_db::source;
use ruff_python_ast::{PythonVersion, Stmt, StmtClassDef, StmtFunctionDef};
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
    modules: Vec<Body>,
    wrappers: Vec<TokenStream>,
    exports: Vec<String>,
    classes: Vec<String>,
    // Each module's `def` lines and their indices, which the module's decorators bind.
    lines: Vec<Vec<(usize, usize)>>,
}

// One module's Rust module: its bodies by optimization level, and its globals.
#[derive(Default)]
struct Body {
    bodies: [Vec<TokenStream>; 3],
    globals: BTreeSet<String>,
}

pub(super) fn emit(
    program: &Program,
    functions: Emitted,
    python: PythonVersion,
) -> Result<(String, Vec<Reference>)> {
    let count = program.modules.len();
    let mut emitter = Emitter {
        modules: (0..count).map(|_| Body::default()).collect(),
        lines: vec![Vec::new(); count],
        ..Emitter::default()
    };
    for ((module, offset), code) in functions {
        let (def, class) = definition(program, module, offset)?;
        emitter.function(program, module, def, class, code)?;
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
    let package = program.modules[0].path.file_stem() == Some("__init__");
    let entry = embedded::embedded(program, 0, &emitter.lines[0]);
    let runners: Vec<_> = (1..count)
        .map(|module| {
            let source = embedded::embedded(program, module, &emitter.lines[module]);
            let run = format_ident!("run{module}");
            quote! {
                fn #run(module: &Bound<'_, PyModule>) -> PyResult<()> {
                    let py = module.py();
                    let optimize = py.import("sys")?.getattr("flags")?.getattr("optimize")?.extract::<usize>()?.min(2);
                    let globals = module.dict();
                    #source
                    Ok(())
                }
            }
        })
        .collect();
    let bundle = bundle(program);
    // `early_bundle!` explains why these releases start the bundle early.
    let early = python < PythonVersion::PY313;
    let finder = finder(&bundle, &program.modules[0].name, package, early);
    let imported = exports::public_imports(program);
    emitter.finish(
        &program.modules[0].name,
        package,
        &entry,
        &runners,
        finder,
        &imported,
    )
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

// The function or method that starts at `offset` in `module`, with its class
// if it is a method.
fn definition<'a>(
    program: &'a Program,
    module: usize,
    offset: TextSize,
) -> Result<(&'a StmtFunctionDef, Option<&'a StmtClassDef>)> {
    program.modules[module]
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

// The modules that the extension bundles, as the table the runtime installs:
// each bundled module with its runner, and each directory that holds bundled
// modules but has no `__init__.py`. Returns nothing when the entry is alone.
fn bundle(program: &Program) -> Vec<TokenStream> {
    let entry = program.modules[0].name.as_str();
    let names: BTreeSet<&str> = program
        .modules
        .iter()
        .map(|module| module.name.as_str())
        .collect();
    let mut table = Vec::new();
    let mut directories = BTreeSet::new();
    for (module, source) in program.modules.iter().enumerate().skip(1) {
        let name = source.name.as_str();
        let mut ancestor = name;
        while let Some((parent, _)) = ancestor.rsplit_once('.') {
            if parent != entry && !names.contains(parent) {
                directories.insert(parent);
            }
            ancestor = parent;
        }
        let run = format_ident!("run{module}");
        let (kind, rel) = if source.path.file_name() == Some("__init__.py") {
            (
                quote!(ferropy_cpython::bundle::Kind::Package(#run)),
                format!("{}/__init__.py", name.replace('.', "/")),
            )
        } else {
            (
                quote!(ferropy_cpython::bundle::Kind::Module(#run)),
                format!("{}.py", name.replace('.', "/")),
            )
        };
        let text = source::source_text(source.model.db(), source.model.file()).to_string();
        table.push(quote! {
            ferropy_cpython::bundle::Module { name: #name, path: #rel, kind: #kind, source: #text }
        });
    }
    for directory in directories {
        let rel = directory.replace('.', "/");
        table.push(quote! {
            ferropy_cpython::bundle::Module { name: #directory, path: #rel, kind: ferropy_cpython::bundle::Kind::Namespace, source: "" }
        });
    }
    table
}

// The bodies of every module, each optimization level in its own Rust module.
fn module_bodies(modules: Vec<Body>) -> impl Iterator<Item = TokenStream> {
    modules
        .into_iter()
        .enumerate()
        .flat_map(|(module, Body { bodies, globals })| {
            let globals: Vec<String> = globals.into_iter().collect();
            bodies
                .into_iter()
                .enumerate()
                .map(move |(optimize, bodies)| {
                    let name = format_ident!("m{module}o{optimize}");
                    let globals = globals.iter().map(|name| {
                        let ident = global_ident(name);
                        quote!(static #ident: Global = Global::new(#name);)
                    });
                    quote!(mod #name { use super::*; #(#globals)* #(#bodies)* })
                })
        })
}

// The code that serves the bundled modules.
struct Finder {
    // Items that start the bundle when CPython creates the entry's module.
    items: TokenStream,
    // The statements that make the private namespace and install the finder.
    install: TokenStream,
    // The statement that publishes submodules once the entry's top level has run.
    publish: TokenStream,
}

// A package entry names itself, so that the finder can accept submodules of
// its private namespace.
fn finder(bundle: &[TokenStream], name: &str, package: bool, early: bool) -> Finder {
    let private = quote!(let private = PyModule::new(py, module.name()?.to_str()?)?;);
    if bundle.is_empty() {
        return Finder {
            items: TokenStream::new(),
            install: private,
            publish: TokenStream::new(),
        };
    }
    let package = if package {
        quote!(Some(#name))
    } else {
        quote!(None)
    };
    let install = quote! {
        #private
        let finder = ferropy_cpython::bundle::install(module, &private, #package, &[#(#bundle),*])?;
    };
    let publish = quote!(ferropy_cpython::bundle::publish(&finder)?;);
    if !early {
        return Finder {
            items: TokenStream::new(),
            install,
            publish,
        };
    }
    let symbol = format!("PyInit_{name}");
    Finder {
        items: quote! {
            fn start(module: &Bound<'_, PyModule>) -> PyResult<()> {
                let py = module.py();
                check_version(py)?;
                #install
                drop(finder);
                Ok(())
            }
            ferropy_cpython::early_bundle!(#symbol, module_init, start);
        },
        install: quote! {
            let (private, finder) = ferropy_cpython::bundle::started(module)?;
        },
        publish,
    }
}

impl Emitter {
    fn function(
        &mut self,
        program: &Program,
        module: usize,
        def: &StmtFunctionDef,
        class: Option<&StmtClassDef>,
        code: Code,
    ) -> Result<()> {
        let index = self.references.len();
        let places = &code.places;
        let count = code.sites.len();
        let body = &mut self.modules[module];
        for (optimize, bodies) in body.bodies.iter_mut().enumerate() {
            let path = format!("sites/{optimize}/{index}");
            bodies.push(code.body.clone());
            bodies.push(quote!(static #places: [Site; #count] = include!(#path);));
        }
        body.globals.extend(code.globals);
        let name = def.name.as_str();
        let entry = code.entry;
        if module == 0 && class.is_none() && exports::selected(program, def) {
            self.exports.push(name.to_owned());
        }
        let paths: Vec<_> = (0..3)
            .map(|optimize| format!("references/{optimize}/{index}"))
            .collect();
        let references = paths.iter().map(|path| quote!(include_bytes!(#path)));
        let entries = (0..3).map(|optimize| {
            let ident = format_ident!("m{module}o{optimize}");
            quote!(#ident::#entry)
        });
        self.wrappers.push(quote! {
            #index => {
                let references: [&[u8]; 3] = [#(#references),*];
                let entries: [extension::Entry; 3] = [#(#entries),*];
                // SAFETY: the entry implements this compiler-owned reference for the target interpreter.
                unsafe { extension::wrap(function, references[optimize], entries[optimize]) }
            }
        });
        let model = &program.modules[module].model;
        let line = source::line_index(model.db(), model.file())
            .line_index(cpython::first_line(def))
            .get();
        let def_line = keyword_line(&program.modules[module].model, def)?;
        self.lines[module].push((def_line, index));
        let qualname = match class {
            Some(class) => format!("{}.{}", class.name, def.name),
            None => def.name.to_string(),
        };
        self.references.push(Reference {
            module,
            qualname,
            line: u32::try_from(line)?,
            sites: code.sites,
        });
        Ok(())
    }

    fn finish(
        self,
        name: &str,
        package: bool,
        entry: &TokenStream,
        runners: &[TokenStream],
        finder: Finder,
        imported: &[String],
    ) -> Result<(String, Vec<Reference>)> {
        let Self {
            modules,
            wrappers,
            exports,
            classes,
            references,
            ..
        } = self;
        let function_count = exports.len();
        let class_count = classes.len();
        let imported_count = imported.len();
        let modules = module_bodies(modules);
        let imports = cpython::runtime_imports();
        let Finder {
            items,
            install,
            publish,
        } = finder;
        // The entry can replace its `__path__`, as `pkgutil.extend_path` does.
        let path = package.then(|| {
            quote! {
                if let Some(path) = globals.get_item("__path__")? { module.setattr("__path__", path)?; }
            }
        });
        // `early_bundle!` exports the module's own symbol.
        let symbol = if items.is_empty() {
            name.to_owned()
        } else {
            format!("{name}_module")
        };
        let code = quote! {
            #imports
            use ferropy_cpython::extension;
            use pyo3::{Py, types::{PyCFunction, PyModule, PyModuleMethods as _, PyStringMethods as _}};
            #(#modules)*
            #(#runners)*
            fn native(optimize: usize, index: usize, function: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
                match index {
                    #(#wrappers)*
                    _ => unreachable!("each binding names a compiled function"),
                }
            }
            fn check_version(py: Python<'_>) -> PyResult<()> {
                let expected: (u8, u8, u16, &str, u16) = include!("version.rs");
                if !py.import("sys")?.getattr("version_info")?.eq(expected)? {
                    return Err(pyo3::exceptions::PyImportError::new_err("this extension targets another CPython build; rebuild it for the current interpreter"));
                }
                Ok(())
            }
            #items
            #[pyo3::pymodule(name = #symbol)]
            fn module_init(module: &Bound<'_, PyModule>) -> PyResult<()> {
                let py = module.py();
                check_version(py)?;
                let optimize = py.import("sys")?.getattr("flags")?.getattr("optimize")?.extract::<usize>()?.min(2);
                let name = module.name()?;
                #install
                for (key, value) in module.dict() {
                    if !key.eq("__doc__")? {
                        private.dict().set_item(key, value)?;
                    }
                }
                let modules = py.import("sys")?.getattr("modules")?;
                modules.set_item(&name, &private)?;
                let globals = private.dict();
                let initialize = || -> PyResult<()> {
                    #entry
                    #path
                    #publish
                    let functions: [&str; #function_count] = [#(#exports),*];
                    for name in functions {
                        let function = globals.get_item(name)?.ok_or_else(|| pyo3::exceptions::PyImportError::new_err(format!("missing function {name}")))?;
                        module.add(name, function)?;
                    }
                    let imported: [&str; #imported_count] = [#(#imported),*];
                    for name in imported {
                        if let Some(value) = globals.get_item(name)? {
                            module.add(name, value)?;
                        }
                    }
                    let classes: [&str; #class_count] = [#(#classes),*];
                    for name in classes {
                        if let Some(class) = globals.get_item(name)? {
                            module.add(name, class)?;
                        }
                    }
                    if let Some(doc) = globals.get_item("__doc__")? { module.add("__doc__", doc)?; }
                    Ok(())
                };
                let result = initialize();
                if modules.get_item(&name).is_ok_and(|current| current.is(&private)) {
                    modules.set_item(&name, module)?;
                }
                result?;
                module.setattr("__doc__", globals.get_item("__doc__")?)?;
                Ok(())
            }
        };
        let file = syn::parse2(code).context("internal error: invalid native extension Rust")?;
        Ok((prettyplease::unparse(&file), references))
    }
}
