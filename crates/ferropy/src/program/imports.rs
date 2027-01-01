use std::{borrow::Cow, mem};

use ruff_db::files::File;
use ruff_python_ast::{
    Alias, Expr, PythonVersion, Stmt, StmtImportFrom,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};

use ty_module_resolver::{ImportingFile, ModuleName};

use super::doctests;
use crate::{analysis::dead::Dead, db::TranspilerDb};

/// Which nested import statements [`import_statements`] returns.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Those that bind names in the module's namespace, outside functions
    /// and classes.
    Namespace,
    /// Those that run when the module runs, in class bodies too.
    Eager,
    /// Those in function bodies too.
    All,
}

/// Return the import statements in `body` and the blocks nested in it, in
/// source order, as far as `reach` goes.
pub(crate) fn import_statements(body: &[Stmt], reach: Reach) -> Vec<&Stmt> {
    walk_imports(body, reach)
        .into_iter()
        .map(|(stmt, _)| stmt)
        .collect()
}

/// Return the import statements in `body` outside its `dead` code, then those
/// of the doctest examples in its docstrings if the program runs them, on the
/// release `doctests` gives, each with the range of its docstring.
pub(crate) fn imports_with_doctests<'a>(
    body: &'a [Stmt],
    dead: &Dead,
    doctests: Option<PythonVersion>,
) -> Vec<(Cow<'a, Stmt>, Option<TextRange>)> {
    let doctests = match doctests {
        Some(version) => doctests::imports(body, dead, version),
        None => Vec::new(),
    };
    let doctests = doctests
        .into_iter()
        .map(|(stmt, range)| (Cow::Owned(stmt), Some(range)));
    runtime_imports(body, dead)
        .into_iter()
        .map(|(stmt, _)| (Cow::Borrowed(stmt), None))
        .chain(doctests)
        .collect()
}

/// Return the import statements in `body` outside its `dead` code, each with
/// whether it runs only when a function is called.
pub(crate) fn runtime_imports<'a>(body: &'a [Stmt], dead: &Dead) -> Vec<(&'a Stmt, bool)> {
    let mut imports = walk_imports(body, Reach::All);
    imports.retain(|(stmt, _)| !dead.contains(stmt.range()));
    imports
}

fn walk_imports(body: &[Stmt], reach: Reach) -> Vec<(&Stmt, bool)> {
    struct Imports<'a> {
        found: Vec<(&'a Stmt, bool)>,
        reach: Reach,
        deferred: bool,
    }
    impl<'a> Visitor<'a> for Imports<'a> {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::Import(import) if self.reach == Reach::Eager && import.is_lazy => {}
                Stmt::ImportFrom(import) if self.reach == Reach::Eager && import.is_lazy => {}
                Stmt::Import(_) | Stmt::ImportFrom(_) => self.found.push((stmt, self.deferred)),
                Stmt::ClassDef(_) if self.reach == Reach::Namespace => {}
                Stmt::FunctionDef(_) if matches!(self.reach, Reach::Namespace | Reach::Eager) => {}
                Stmt::FunctionDef(_) => {
                    let deferred = mem::replace(&mut self.deferred, true);
                    visitor::walk_stmt(self, stmt);
                    self.deferred = deferred;
                }
                _ => visitor::walk_stmt(self, stmt),
            }
        }

        // Expressions hold no statements.
        fn visit_expr(&mut self, _: &'a Expr) {}
    }
    let mut imports = Imports {
        found: Vec::new(),
        reach,
        deferred: false,
    };
    imports.visit_body(body);
    imports.found
}

/// Report whether `test` is `TYPE_CHECKING` or `<module>.TYPE_CHECKING`, by
/// name alone, as ty recognizes it.
pub(crate) fn is_type_checking(test: &Expr) -> bool {
    match test {
        Expr::Name(name) => name.id == "TYPE_CHECKING",
        Expr::Attribute(attribute) => attribute.attr.as_str() == "TYPE_CHECKING",
        _ => false,
    }
}

/// Report whether `alias` in `import` names `typing.TYPE_CHECKING`, which is
/// `False` at runtime.
pub(crate) fn imports_type_checking(import: &StmtImportFrom, alias: &Alias) -> bool {
    import.level == 0
        && import.module.as_deref() == Some("typing")
        && alias.name.as_str() == "TYPE_CHECKING"
}

/// Return the name an import alias binds: `import a.b` binds `a`.
pub(crate) fn bound_name(alias: &Alias, from: bool) -> &str {
    match &alias.asname {
        Some(name) => name.as_str(),
        None if from => alias.name.as_str(),
        None => alias.name.split('.').next().unwrap_or_default(),
    }
}

/// Return the modules that an import statement in `file` can name, each package
/// before its submodules.
pub(crate) fn imported_names(db: &TranspilerDb, file: File, stmt: &Stmt) -> Vec<ModuleName> {
    let names: Vec<ModuleName> = match stmt {
        Stmt::Import(import) => import
            .names
            .iter()
            .filter_map(|alias| ModuleName::new(alias.name.as_str()))
            .collect(),
        Stmt::ImportFrom(import) => {
            let importing = ImportingFile::File(file, db.program().resolver_environment(db));
            let Ok(base) = ModuleName::from_import_statement(db, importing, import) else {
                return Vec::new();
            };
            let mut names = vec![base.clone()];
            names.extend(
                import
                    .names
                    .iter()
                    .filter_map(|alias| ModuleName::new(alias.name.as_str()))
                    .map(|name| base.join(&name)),
            );
            names
        }
        _ => Vec::new(),
    };
    let mut ordered = Vec::new();
    for name in names {
        let mut chain: Vec<ModuleName> = name.ancestors().collect();
        chain.reverse();
        for ancestor in chain {
            if !ordered.contains(&ancestor) {
                ordered.push(ancestor);
            }
        }
    }
    ordered
}

#[cfg(test)]
mod tests;
