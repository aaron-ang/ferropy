//! The names a `NameError`'s "Did you mean" hint searches.
//!
//! Every module-level name counts as bound except those kept as state,
//! which the error checks when it is raised.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{
    Expr, ExprName, PythonVersion, Stmt,
    visitor::{self, Visitor},
};
use ruff_python_stdlib::sys;
use ty_python_semantic::types::list_members;

use super::Crate;
use super::module;
use super::state::{Emitter, Shared};
use crate::analysis::{self, frames};
use crate::program::Program;

impl Emitter<'_, '_> {
    // The constant describing a read of the module-level `name` that
    // `rt::Global::name` takes for the hint.
    pub(super) fn missing(&mut self, read: &ExprName) -> TokenStream {
        let python = self.python();
        let parsed = &self.program.modules[self.module].parsed;
        let frame = frames::frame(&self.model, parsed, read, python);
        let name = read.id.as_str();
        let db = self.model.db();
        let self_attribute = python >= PythonVersion::PY312
            && frame.receiver.is_some_and(|receiver| {
                list_members::all_members(db, &self.model.program_environment(), receiver)
                    .iter()
                    .any(|member| member.name == name)
            });
        let standard_library = python >= PythonVersion::PY312 && standard_library(python, name);
        let locals = &frame.locals;
        let missing = quote! {
            rt::Missing {
                name: #name,
                locals: &[#(#locals),*],
                globals: NAMES,
                self_attribute: #self_attribute,
                standard_library: #standard_library,
            }
        };
        let text = missing.to_string();
        let slot = self
            .missing
            .iter()
            .position(|known| known.to_string() == text)
            .unwrap_or_else(|| {
                self.missing.push(missing);
                self.missing.len() - 1
            });
        let id = format_ident!("N{slot}");
        quote!(&#id)
    }
}

// Declare the constants that `Emitter::missing` returns.
pub(super) fn declare(missing: &[TokenStream]) -> TokenStream {
    let constants = missing.iter().enumerate().map(|(slot, missing)| {
        let id = format_ident!("N{slot}");
        quote!(const #id: rt::Missing = #missing;)
    });
    quote!(#(#constants)*)
}

// `sys.stdlib_module_names`, which ruff's list matches once it drops the
// test modules and adds `__future__`.
fn standard_library(python: PythonVersion, name: &str) -> bool {
    let test = ["_test", "xx", "_xx", "__hello", "__phello", "_ctypes_test"]
        .iter()
        .any(|prefix| name.starts_with(prefix));
    name == "__future__" || (sys::is_known_standard_library(python.minor, name) && !test)
}

/// The names of module `index` in the order its namespace holds them, for
/// the hints its `items` raise: the attributes the import system sets, then
/// each name the module binds, in the order its code first binds it.
pub(super) fn names(
    program: &Program,
    shared: &Shared,
    index: usize,
    items: &TokenStream,
) -> TokenStream {
    if !module::identifiers(items).contains("NAMES") {
        return TokenStream::new();
    }
    let module = &program.modules[index];
    let db = module.model.db();
    let python = module.model.program_file().program(db).python_version(db);
    let body = &module.parsed.syntax().body;
    let mut bound: Vec<&str> = Vec::new();
    for stmt in analysis::reachable(&module.model, body) {
        for name in analysis::stored_names(stmt) {
            if !bound.contains(&name) {
                bound.push(name);
            }
        }
    }
    let main = index == 0 && shared.kind == Crate::Binary;
    let package = module.path.file_name() == Some("__init__.py");
    let dunders = dunders(python, main, package, annotated(body));
    let dunders = dunders.iter().map(|name| quote!(rt::Name::Bound(#name)));
    let bound = bound.iter().map(|&name| {
        if let Some((slot, _)) = shared.globals.get(&(index, name.to_owned())) {
            let id = format_ident!("G{slot}");
            quote!(rt::Name::Checked(#name, || rt::Global::bound(&#id)))
        } else {
            quote!(rt::Name::Bound(#name))
        }
    });
    quote!(const NAMES: &[rt::Name] = &[#(#dunders,)* #(#bound),*];)
}

// The attributes the import system sets on a module, as each release
// leaves them when the traceback prints. Before printing an uncaught
// error, 3.13 and later remove `__file__` and `__cached__` from `__main__`.
fn dunders(python: PythonVersion, main: bool, package: bool, annotated: bool) -> Vec<&'static str> {
    let mut names = vec![
        "__name__",
        "__doc__",
        "__package__",
        "__loader__",
        "__spec__",
    ];
    let annotations: &[&str] = if python >= PythonVersion::PY314 {
        if annotated {
            &["__annotate__", "__conditional_annotations__"]
        } else {
            &[]
        }
    } else if main || annotated {
        &["__annotations__"]
    } else {
        &[]
    };
    let file: &[&str] = if python >= PythonVersion::PY315 {
        &["__file__"]
    } else {
        &["__file__", "__cached__"]
    };
    if main {
        if python < PythonVersion::PY314 {
            names.extend(annotations);
        }
        names.push("__builtins__");
        if python < PythonVersion::PY313 {
            names.extend(file);
        }
        if python >= PythonVersion::PY314 {
            names.extend(annotations);
        }
    } else {
        if package {
            names.push("__path__");
        }
        names.extend(file);
        names.push("__builtins__");
        names.extend(annotations);
    }
    names
}

// Whether the module's own code annotates a name.
fn annotated(body: &[Stmt]) -> bool {
    struct Annotations(bool);
    impl<'a> Visitor<'a> for Annotations {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::AnnAssign(assign) if assign.target.is_name_expr() => self.0 = true,
                Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
                _ => visitor::walk_stmt(self, stmt),
            }
        }

        fn visit_expr(&mut self, _: &'a Expr) {}
    }
    let mut annotations = Annotations(false);
    annotations.visit_body(body);
    annotations.0
}
