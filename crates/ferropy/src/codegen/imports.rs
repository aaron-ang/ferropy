//! Emit import statements and check that the names they bind are bound
//! where code reads them.

use std::collections::HashSet;

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Alias, Expr, ExprName, Stmt};
use ruff_text_size::Ranged;
use ty_python_semantic::{HasType, types::Type};

use super::{Emitter, Unsupported, expr::Typed, finals, scope::Access};
use crate::rust_type::RustType;

// The name an import alias binds: `import a.b` binds `a`.
fn bound_name(alias: &Alias, from: bool) -> &str {
    match &alias.asname {
        Some(name) => name.as_str(),
        None if from => alias.name.as_str(),
        None => alias.name.split('.').next().unwrap_or_default(),
    }
}

// Return the names that the imports among `stmts` bind.
fn bound_names<'s>(stmts: impl IntoIterator<Item = &'s Stmt>) -> HashSet<String> {
    let mut names = HashSet::new();
    for stmt in stmts {
        let (aliases, from) = match stmt {
            Stmt::Import(import) => (&import.names, false),
            Stmt::ImportFrom(import) => (&import.names, true),
            _ => continue,
        };
        names.extend(
            aliases
                .iter()
                .map(|alias| bound_name(alias, from).to_owned()),
        );
    }
    names
}

// Run `guard`, if any, before evaluating `value`.
pub(super) fn guarded(guard: Option<TokenStream>, (value, ty): Typed) -> Typed {
    match guard {
        Some(guard) => (quote!({ #guard #value }), ty),
        None => (value, ty),
    }
}

impl Emitter<'_, '_> {
    // Find the names that imports bind before the module runs any code that
    // could call its functions. Its functions read them without a check.
    pub(super) fn find_early_imports(&mut self, suite: &[&Stmt]) {
        let prefix = suite
            .iter()
            .copied()
            .take_while(|&stmt| finals::inert(stmt));
        self.early = bound_names(prefix);
    }

    // Run the initializers of the modules an import names, in order, then
    // bind the names it imports. A module or function has no runtime value,
    // since ty resolves every use of a module and functions are called by
    // path, so its name only records that the import ran. Importing `typing`
    // has no effect a program can observe.
    pub(super) fn import(&mut self, stmt: &Stmt) -> Result<()> {
        for module in self.program.imports(self.module, stmt) {
            let module = format_ident!("m{module}");
            self.push(quote!(crate::#module::run()?;));
        }
        let import = match stmt {
            Stmt::ImportFrom(import) => import,
            Stmt::Import(import) => {
                for alias in &import.names {
                    self.bind_import(bound_name(alias, false));
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        let source = self.program.source_index(self.module, import);
        for alias in &import.names {
            let name = alias.asname.as_ref().unwrap_or(&alias.name);
            let marker = matches!(
                alias.inferred_type(&self.model),
                Some(Type::ModuleLiteral(_) | Type::FunctionLiteral(_))
            );
            match source {
                Some(source) if !marker => {
                    let narrowed = self.ty(alias)?;
                    let (value, ty) =
                        self.read_global(source, alias.name.as_str(), narrowed, Access::Import);
                    self.bind(name.as_str(), name.range(), value, ty)?;
                }
                _ => self.bind_import(name.as_str()),
            }
        }
        Ok(())
    }

    // Bind a name that an import gives no runtime value. Module state
    // records the binding when a function checks it.
    fn bind_import(&mut self, name: &str) {
        self.bound.insert(name.to_owned());
        self.poisoned.remove(name);
        let key = (self.module, name.to_owned());
        if self.returns.is_none()
            && let Some(&(_, RustType::None)) = self.shared.globals.get(&key)
        {
            let (path, _) = self.global(self.module, name, RustType::None);
            self.push(quote!(rt::Global::store(&#path, ());));
        }
    }

    // Check the name at the base of a module expression such as `pkg.core`.
    pub(super) fn guard_module(&mut self, expr: &Expr) -> Result<Option<TokenStream>> {
        let mut base = expr;
        while let Expr::Attribute(attr) = base {
            base = &attr.value;
        }
        match base {
            Expr::Name(name) => self.guard(name),
            _ => Ok(None),
        }
    }

    // Check a function name that an import binds, as a call reads it.
    pub(super) fn guard_function(&mut self, name: &ExprName) -> Result<Option<TokenStream>> {
        let db: &dyn ty_python_core::Db = self.model.db();
        let imported = self
            .model
            .reaching_definitions(name)
            .is_some_and(|reaching| {
                let definitions = reaching.definitions();
                !definitions.is_empty()
                    && definitions
                        .iter()
                        .all(|definition| definition.kind(db).is_import())
            });
        if imported { self.guard(name) } else { Ok(None) }
    }

    // Return the check that a name an import binds is bound where code reads
    // it, which Python reports as a `NameError`. A function can run before
    // the module's import does, so it checks module state, unless the import
    // runs before any call can. Elsewhere, every path must have bound it.
    fn guard(&mut self, name: &ExprName) -> Result<Option<TokenStream>> {
        let key = name.id.as_str();
        if self.returns.is_some() && self.module_level(name) {
            if self.early.contains(key) {
                return Ok(None);
            }
            let (path, _) = self.global(self.module, key, RustType::None);
            return Ok(Some(quote!(rt::Global::name(&#path, #key)?;)));
        }
        if self.bound.contains(key) {
            return Ok(None);
        }
        Err(Unsupported::error(
            name,
            "possibly-unbound",
            format!("reading `{key}` before every path assigns it"),
            false,
        ))
    }
}
