//! Semantic queries isolated from `codegen/`, returning plain data and plan
//! types so emitters do not depend directly on `ty_*` internals.

pub(crate) mod builtin_methods;
pub(crate) mod builtins;
pub(crate) mod c_abi;
pub(crate) mod call_free;
pub(crate) mod captures;
pub(crate) mod classes;
pub(crate) mod exceptions;
pub(crate) mod imports;
pub(crate) mod iteration;
pub(crate) mod ordering;
pub(crate) mod projection;
pub(crate) mod recovery;
pub(crate) mod shared_methods;
pub(crate) mod types;

use anyhow::{Context as _, Result, anyhow};
use ruff_db::source;
use ruff_python_ast::{Expr, ExprRef, Stmt};
use ruff_python_stdlib::{builtins as stdlib_builtins, identifiers};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::types::Type;

use super::ops::HirPythonVersion;

use crate::analysis::{
    Model as AnalysisModel, aliases::InferredType, classes::Classes, dunder::Dunder,
    enums::Enumeration, managers,
};
use crate::diagnostics;
use crate::program::{self, Module, Program};
use crate::rust_type::{self, RustType, UnsupportedType};

/// Opaque semantic model handle passed through `codegen/` without importing `ty_*`.
pub(crate) type Model<'db> = AnalysisModel<'db>;

/// Opaque Python module name handle passed through `codegen` without importing `ty_*`.
pub(crate) type ModuleName = ty_module_resolver::ModuleName;

/// Opaque file handle passed through `codegen` without importing `ruff_db`.
pub(crate) type File = ruff_db::files::File;

/// Opaque system path handle passed through `codegen` without importing `ruff_db`.
pub(crate) type SystemPath = ruff_db::system::SystemPath;

/// Opaque owned system path passed through `codegen` without importing `ruff_db`.
pub(crate) type SystemPathBuf = ruff_db::system::SystemPathBuf;

/// Opaque Python version passed through `codegen` without importing `ruff_python_ast`.
pub(crate) type PythonVersion = ruff_python_ast::PythonVersion;

/// Return the source text of `module`.
pub(crate) fn module_source_text(module: &Module<'_>) -> String {
    source::source_text(module.model.db(), module.model.file()).to_string()
}

/// Report whether `name` is a Python builtin in the given minor release.
pub(crate) fn is_python_builtin(name: &str, minor: u8) -> bool {
    stdlib_builtins::is_python_builtin(name, minor, false)
}

/// Report whether `name` is a valid Python identifier.
pub(crate) fn is_identifier(name: &str) -> bool {
    identifiers::is_identifier(name)
}

/// Return the `(module_name, range)` pairs for runtime imports in `module`.
pub(crate) fn runtime_import_names<'a>(module: &'a Module<'_>) -> Vec<(&'a str, TextRange)> {
    let mut found = Vec::new();
    for (stmt, _) in program::runtime_imports(module.parsed.suite(), &module.dead) {
        match stmt {
            Stmt::Import(import) => {
                found.extend(
                    import
                        .names
                        .iter()
                        .map(|alias| (alias.name.as_str(), alias.range())),
                );
            }
            Stmt::ImportFrom(import) if import.level == 0 => {
                found.extend(
                    import
                        .module
                        .iter()
                        .map(|name| (name.as_str(), name.range())),
                );
            }
            _ => {}
        }
    }
    found
}

/// Construct an owned semantic model for `module` in `program`.
pub(crate) fn module_model<'db>(program: &Program<'db>, module: usize) -> Model<'db> {
    let model = &program.modules[module].model;
    Model::new(model.db(), model.program_file())
}

/// Read-only semantic context for resolving queries within a module.
pub(crate) struct Context<'a, 'db> {
    pub(crate) program: &'a Program<'db>,
    pub(crate) module: usize,
    pub(crate) model: &'a Model<'db>,
    pub(crate) classes: &'a Classes<'a, 'db>,
    pub(crate) class: Option<usize>,
    pub(crate) defining: Option<usize>,
}

impl<'a, 'db> Context<'a, 'db> {
    pub(crate) fn location(&self, offset: TextSize) -> String {
        let position = diagnostics::position(self.model.db(), self.model.file(), offset);
        format!("{}:{position}", self.program.modules[self.module].path)
    }

    pub(crate) fn python(&self) -> HirPythonVersion {
        let db = self.model.db();
        self.model
            .program_file()
            .program(db)
            .python_version(db)
            .into()
    }

    pub(crate) fn python_type<'e>(&self, expr: impl Into<ExprRef<'e>>) -> String {
        expr.into().inferred_type(self.model).map_or_else(
            || "unknown".to_owned(),
            |ty| {
                ty.display(self.model.db(), &self.model.program_environment())
                    .to_string()
            },
        )
    }

    pub(crate) fn rust_type(&self, ty: Type<'db>) -> Result<RustType, UnsupportedType> {
        let classes = self.program.classes.scope(self.defining.or(self.class));
        let environment = self.model.program_environment();
        rust_type::to_rust_type(self.model.db(), &environment, classes, ty)
    }

    pub(crate) fn ty(&self, node: &(impl InferredType + Ranged)) -> Result<RustType> {
        let ty = node
            .inferred_type(self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(node.start())))?;
        if managers::opaque_type(self.model, ty) && self.exit_parameter(node.range()) {
            return Ok(RustType::Exception.optional());
        }
        self.rust_type(ty)
            .with_context(|| self.location(node.start()))
    }

    pub(crate) fn enumeration(&self, expr: &Expr) -> Option<&'a Enumeration<'a, 'db>> {
        let ty = expr.inferred_type(self.model)?;
        let (class, true) = self.classes.exact(self.model, ty, self.class)? else {
            return None;
        };
        self.classes.entries[class].enumeration.as_ref()
    }

    // Report whether `range` is a parameter that holds the exception of an
    // `__exit__` method in place of its class or traceback: its annotation, or a
    // read of it in the method.
    fn exit_parameter(&self, range: TextRange) -> bool {
        let Some(class) = self.defining.or(self.class) else {
            return false;
        };
        let class = &self.classes.entries[class];
        if class.module != self.module {
            return false;
        }
        let exit = class.statement.body.iter().find_map(|statement| {
            statement
                .as_function_def_stmt()
                .filter(|def| def.name.parse::<Dunder>().is_ok_and(Dunder::exits))
                .filter(|def| def.range().contains_range(range))
        });
        let Some(exit) = exit else {
            return false;
        };
        let source = source::source_text(self.model.db(), self.model.file());
        exit.parameters
            .iter_non_variadic_params()
            .filter_map(|param| Some((param.name(), param.annotation()?)))
            .filter(|(_, annotation)| managers::opaque_annotation(self.model, annotation))
            .any(|(name, annotation)| {
                annotation.range() == range || name.as_str() == &source[range]
            })
    }
}
