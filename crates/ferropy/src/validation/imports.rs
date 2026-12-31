//! Check imports and the attributes of modules.

use std::collections::HashSet;

use ruff_db::parsed::ParsedModuleRef;
use ruff_python_ast::{
    Alias, Expr, ExprAttribute, PythonVersion, Stmt, StmtFunctionDef, StmtImportFrom,
};
use ruff_text_size::{Ranged, TextRange};

use ty_python_semantic::{SemanticModel, types::Type};

use super::Validator;
use crate::{
    analysis::{self, aliases::InferredType},
    library, marker,
    program::{self, Source},
    syntax::Unsupported,
};

impl<'a> Validator<'a, '_> {
    // A module's `__lazy_modules__` makes the imports it lists lazy from
    // Python 3.15.
    pub(super) fn lazy_modules(&mut self, parsed: &ParsedModuleRef) {
        let db = self.model.db();
        if self.model.program_file().program(db).python_version(db) < PythonVersion::PY315 {
            return;
        }
        for definition in analysis::global_definitions(self.model, "__lazy_modules__") {
            let range = definition.kind(db).target_range(parsed);
            self.unsupported(range, &Unsupported::new("`__lazy_modules__`", true));
        }
    }

    pub(super) fn visit_import_from(&mut self, import: &'a StmtImportFrom) {
        let range = import.module.as_ref().map_or(import.range(), Ranged::range);
        if import.is_lazy {
            // The gate rejects a lazy import, and the names it binds are
            // unchecked, as those of a rejected import are.
            self.import(import.module.as_deref(), import.level, range);
            self.taint_names(&import.names);
        } else if !Self::traceback_import(import)
            && self.import(import.module.as_deref(), import.level, range)
        {
            self.taint_names(&import.names);
        } else {
            match self
                .program
                .source(self.module, import.module.as_deref(), import.level)
            {
                Source::FirstParty => self.first_party_import(import),
                Source::Inert => {
                    for alias in &import.names {
                        self.check_inert(import, alias);
                    }
                }
                Source::Library(module) => self.library_import(import, &module),
                _ => {}
            }
        }
    }

    // Report the names that `from module import` takes but the runtime does
    // not provide, and taint them. A `*` import binds names that cannot be
    // checked.
    fn library_import(&mut self, import: &StmtImportFrom, module: &str) {
        for alias in &import.names {
            // The syntax check reports `import *`.
            if alias.name.as_str() == "*" {
                continue;
            }
            if library::item(module, &alias.name).is_none() {
                let name = alias.asname.as_ref().unwrap_or(&alias.name);
                self.tainted.insert(name.range());
                let construct = format!("`{module}.{}`", alias.name);
                self.unsupported(alias.range(), &Unsupported::new(construct, true));
            }
        }
    }

    fn taint_names(&mut self, names: &[Alias]) {
        for alias in names {
            let name = alias.asname.as_ref().unwrap_or(&alias.name);
            self.tainted.insert(name.range());
        }
    }

    // Report whether `import` binds `TracebackType` from `types`, which the
    // `__exit__` parameters can annotate.
    fn traceback_import(import: &StmtImportFrom) -> bool {
        import.level == 0
            && import.module.as_deref() == Some("types")
            && import
                .names
                .iter()
                .all(|alias| alias.name.as_str() == "TracebackType")
    }

    // Check an attribute of a first-party module, a value of that module, and
    // report whether `expr` is one.
    pub(super) fn module_attribute(&mut self, expr: &'a Expr) -> bool {
        let Expr::Attribute(attr) = expr else {
            return false;
        };
        if library::module_of(self.model, &attr.value).is_some() {
            self.library_attribute(expr, attr);
            return true;
        }
        if self.program.module_of(self.module, &attr.value).is_none()
            && !marker::module(self.program, self.model, &attr.value)
        {
            return false;
        }
        if attr.ctx.is_load() {
            // The module reports a value's error where it binds the value,
            // but that of a function or a class only where code uses it. A
            // module that always raises leaves its names without a type.
            if let Some(Type::FunctionLiteral(_) | Type::ClassLiteral(_) | Type::Never) =
                expr.inferred_type(self.model)
            {
                self.check_type_from(expr, &[]);
            } else {
                self.check_type(expr);
                let module = self.program.module_of(self.module, &attr.value);
                self.check_outside(
                    expr.range(),
                    expr.inferred_type(self.model),
                    module,
                    &attr.attr,
                );
            }
        } else {
            let unsupported = Unsupported::new("assigning to another module's attribute", false);
            self.unsupported(expr.range(), &unsupported);
        }
        true
    }

    // Check an attribute of a standard library module that the runtime
    // provides names of. Only a name the runtime provides can be read.
    pub(super) fn library_attribute(&mut self, expr: &Expr, attr: &ExprAttribute) {
        if !attr.ctx.is_load() {
            let unsupported = Unsupported::new("assigning to another module's attribute", false);
            self.unsupported(expr.range(), &unsupported);
        } else if let Some(module) = library::module_of(self.model, &attr.value)
            && library::item(&module, &attr.attr).is_none()
        {
            let construct = format!("`{module}.{}`", attr.attr);
            self.unsupported(expr.range(), &Unsupported::new(construct, true));
        } else if let Some(module) = library::module_of(self.model, &attr.value)
            && let Some(library::Item::Annotation | library::Item::ClassSyntax) =
                library::item(&module, &attr.attr)
        {
            let construct = format!("`{module}.{}` as a value", attr.attr);
            self.unsupported(expr.range(), &Unsupported::new(construct, true));
        }
    }

    // Report an import the program cannot include, and whether it was
    // rejected.
    pub(super) fn import(&mut self, name: Option<&str>, level: u32, range: TextRange) -> bool {
        let unsupported = match self.program.source(self.module, name, level) {
            Source::Inert | Source::FirstParty | Source::Library(_) => return false,
            Source::Unresolved => return true,
            Source::Entry => Unsupported::new("importing the entry module", false),
            Source::Stub(name) => {
                Unsupported::new(format!("importing `{name}` from a stub file"), false)
            }
            Source::Skipped(name) => unparsable(&name),
            Source::External(name) => Unsupported::new(
                format!("importing `{name}` from outside the source root"),
                true,
            ),
        };
        self.unsupported(range, &unsupported);
        true
    }

    fn first_party_import(&mut self, import: &StmtImportFrom) {
        let source = self
            .model
            .resolve_module(import.module.as_deref(), import.level)
            .and_then(|module| module.file(self.model.db()))
            .and_then(|file| self.program.module_index(file));
        for alias in &import.names {
            if source.is_some_and(|module| self.tainted_global(module, &alias.name)) {
                let name = alias.asname.as_ref().unwrap_or(&alias.name);
                self.tainted.insert(name.range());
                self.tainted.insert(alias.range());
            } else {
                if !source.is_some_and(|source| self.program.names_alias(source, &alias.name)) {
                    self.check_imported(alias);
                }
                let ty = alias.inferred_type(self.model);
                self.check_outside(alias.range(), ty, source, &alias.name);
            }
        }
    }

    // A name that `from` imports from a first-party module becomes a value of
    // the importing module, unless it is a function or a module. ty reports a
    // name the module lacks.
    fn check_imported(&mut self, alias: &Alias) {
        let db = self.model.db();
        let Some(ty) = alias.inferred_type(self.model) else {
            return;
        };
        if let Type::ModuleLiteral(literal) = ty
            && self.program.skips(db, literal.module(db))
        {
            let name = alias.asname.as_ref().unwrap_or(&alias.name);
            self.tainted.insert(name.range());
            self.tainted.insert(alias.range());
            self.unsupported(alias.range(), &unparsable(literal.module(db).name(db)));
            return;
        }
        if let Type::ModuleLiteral(literal) = ty
            && program::stub(db, literal.module(db))
            && literal.module(db).file(db) != Some(self.program.marker_stub)
        {
            let name = literal.module(db).name(db);
            let construct = format!("importing `{name}` from a stub file");
            self.unsupported(alias.range(), &Unsupported::new(construct, false));
            return;
        }
        if matches!(
            ty,
            Type::ModuleLiteral(_) | Type::FunctionLiteral(_) | Type::Dynamic(_)
        ) || analysis::aliases::is_type_object(self.model, ty)
            || self.rust_type(ty).is_ok()
            || matches!(self.classes.exact(self.model, ty, None), Some((_, true)))
        {
            return;
        }
        let reason = format!("has type {}", ty.display(db, &self.environment));
        let message = format!("`{}` {reason}", alias.name);
        self.report.add(
            self.model.file(),
            alias.range(),
            "unsupported-type",
            message,
        );
    }

    // An inert import binds no native value other than `TYPE_CHECKING`, so
    // only a type, a function or a name the strict gate rejects by its type
    // can be imported.
    fn check_inert(&mut self, import: &StmtImportFrom, alias: &Alias) {
        if program::imports_type_checking(import, alias) {
            return;
        }
        let Some(ty) = alias.inferred_type(self.model) else {
            return;
        };
        if matches!(ty, Type::ModuleLiteral(_) | Type::FunctionLiteral(_))
            || self.rust_type(ty).is_err()
        {
            return;
        }
        let construct = format!(
            "importing the value `{}` from `{}`",
            alias.name,
            import.module.as_deref().unwrap_or_default()
        );
        self.unsupported(alias.range(), &Unsupported::new(construct, false));
        let name = alias.asname.as_ref().unwrap_or(&alias.name);
        self.tainted.insert(name.range());
    }
}

// Report whether an import directly in the body of `outer` binds a name.
pub(super) fn imports(outer: &StmtFunctionDef, binding: TextRange) -> bool {
    outer.body.iter().any(|stmt| {
        matches!(stmt, Stmt::Import(_) | Stmt::ImportFrom(_))
            && stmt.range().contains_range(binding)
    })
}

fn unparsable(name: &str) -> Unsupported {
    let construct = format!("importing `{name}`, which does not parse,");
    Unsupported::new(construct, false)
}

// The names that the imports in `body` bind in its scope, including those in
// blocks but not in functions.
pub(super) fn imported<'a>(model: &SemanticModel, body: &'a [Stmt]) -> HashSet<&'a str> {
    let mut names = HashSet::new();
    for stmt in program::import_statements(body, program::Reach::Namespace) {
        if analysis::unreachable(model, stmt.range()) {
            continue;
        }
        match stmt {
            Stmt::Import(import) => {
                for alias in &import.names {
                    let bound = alias.asname.as_ref().map_or_else(
                        || alias.name.split('.').next().unwrap_or_default(),
                        |name| name.as_str(),
                    );
                    names.insert(bound);
                }
            }
            Stmt::ImportFrom(import) => {
                for alias in &import.names {
                    names.insert(alias.asname.as_ref().unwrap_or(&alias.name).as_str());
                }
            }
            _ => {}
        }
    }
    names
}
