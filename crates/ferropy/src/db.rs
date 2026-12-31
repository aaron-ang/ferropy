//! Salsa database that ty needs before it can answer type questions.

use std::{fs, path, sync::Arc};

use anyhow::{Context, Result, anyhow};
use ruff_db::Db as SourceDb;
use ruff_db::diagnostic::Diagnostic;
use ruff_db::files::{self, File, Files};
use ruff_db::source::SourceText;
use ruff_db::system::{OsSystem, System, SystemPath, SystemPathBuf};
use ruff_db::vendored::VendoredFileSystem;
use salsa::{Setter, Storage};
use tempfile::TempDir;
use ty_module_resolver::{Db as ModuleResolverDb, FallibleStrategy, SearchPathSettings};
use ty_python_core::platform::PythonPlatform;
use ty_python_core::program::ProgramSettings;
use ty_python_core::{Program, ProgramFile};
use ty_python_semantic::dependency::DependencyMetadata;
use ty_python_semantic::lint::{LintRegistry, RuleSelection};
use ty_python_semantic::{AnalysisSettings, PythonVersionWithSource};

use crate::marker;

/// Salsa database for a source root and its Python type-checking settings.
#[salsa::db]
#[derive(Clone)]
pub struct TranspilerDb {
    storage: Storage<Self>,
    marker_root: Arc<TempDir>,
    files: Arc<Files>,
    system: OsSystem,
    vendored: VendoredFileSystem,
    rule_selection: Arc<RuleSelection>,
    analysis_settings: Arc<AnalysisSettings>,
    program_settings: Arc<ProgramSettings>,
}

impl TranspilerDb {
    /// Builds a database that resolves first-party imports from `src_root`
    /// and the standard library from ty's bundled typeshed stubs.
    ///
    /// # Errors
    ///
    /// Returns an error if the absolute source root cannot be resolved as UTF-8,
    /// the embedded marker package cannot be written or ty cannot configure
    /// its import search paths.
    pub fn new(src_root: SystemPathBuf, python_version: PythonVersionWithSource) -> Result<Self> {
        let src_root = SystemPathBuf::from_path_buf(path::absolute(src_root)?)
            .map_err(|path| anyhow!("Source root is not valid UTF-8: {}", path.display()))?;
        let system = OsSystem::new(&src_root);
        let vendored = ty_vendored::file_system().clone();
        let marker_root = tempfile::tempdir().context("Cannot create marker stub directory")?;
        let marker_package = marker_root.path().join("ferropy");
        fs::create_dir(&marker_package)?;
        fs::write(marker_package.join("__init__.py"), marker::SOURCE)?;
        fs::write(
            marker_package.join("__init__.pyi"),
            include_str!("../python/ferropy/__init__.pyi"),
        )?;
        let marker_path = SystemPathBuf::from_path_buf(marker_root.path().to_path_buf())
            .map_err(|_| anyhow!("Marker stub path is not UTF-8"))?;
        let search_paths = SearchPathSettings::new(vec![src_root, marker_path])
            .to_search_paths(&system, &vendored, &FallibleStrategy)
            .context("Invalid search path settings")?;

        let program_settings = ProgramSettings {
            python_environment: Ok(None),
            python_version,
            python_platform: PythonPlatform::default(),
            search_paths,
        };

        let db = Self {
            storage: Storage::new(None),
            marker_root: Arc::new(marker_root),
            files: Arc::default(),
            system,
            vendored,
            rule_selection: Arc::new(RuleSelection::from_registry(
                ty_python_semantic::default_lint_registry(),
            )),
            analysis_settings: Arc::new(AnalysisSettings {
                // Items of a container that a test narrowed `object` to are
                // objects, which have a native type, rather than unknown.
                strict_generic_narrowing: true,
                ..AnalysisSettings::default()
            }),
            program_settings: Arc::new(program_settings),
        };
        db.program_settings
            .search_paths
            .try_register_static_roots(&db);

        Ok(db)
    }

    /// A database with the same settings that has read no file yet.
    pub(crate) fn fresh(&self) -> Self {
        let fresh = Self {
            storage: Storage::new(None),
            files: Arc::default(),
            ..self.clone()
        };
        fresh
            .program_settings
            .search_paths
            .try_register_static_roots(&fresh);
        fresh
    }

    /// Give `file` the source `text` instead of the one on disk.
    pub(crate) fn replace(&mut self, file: File, text: SourceText) {
        file.set_source_text_override(self).to(Some(text));
    }

    pub(crate) fn embedded_root(&self) -> SystemPathBuf {
        SystemPathBuf::from_path_buf(self.marker_root.path().to_path_buf())
            .expect("marker path is UTF-8")
    }

    pub(crate) fn marker_file(&self) -> File {
        let path = self.marker_root.path().join("ferropy/__init__.pyi");
        let path = SystemPath::from_std_path(&path).expect("marker path is UTF-8");
        files::system_path_to_file(self, path).expect("embedded marker stub exists")
    }

    /// Program is interned, so repeated calls with the same settings return the same value.
    pub fn program(&self) -> Program<'_> {
        Program::from_settings(self, &self.program_settings)
    }
}

#[salsa::db]
impl salsa::Database for TranspilerDb {}

#[salsa::db]
impl SourceDb for TranspilerDb {
    fn vendored(&self) -> &VendoredFileSystem {
        &self.vendored
    }

    fn system(&self) -> &dyn System {
        &self.system
    }

    fn files(&self) -> &Files {
        &self.files
    }
}

#[salsa::db]
impl ModuleResolverDb for TranspilerDb {}

#[salsa::db]
impl ty_python_core::Db for TranspilerDb {
    fn should_check_file(&self, file: File) -> bool {
        !file.path(self).is_vendored_path()
    }
}

#[salsa::db]
impl ty_python_semantic::Db for TranspilerDb {
    fn check_file(&self, file: File) -> Vec<Diagnostic> {
        if !ty_python_core::Db::should_check_file(self, file) {
            return Vec::new();
        }

        ty_python_semantic::check_file_unwrap(self, self.program_file(file))
    }

    fn program_file(&self, file: File) -> ProgramFile<'_> {
        self.program().program_file(self, file)
    }

    fn project_root(&self, _file: File) -> &SystemPath {
        self.system.current_directory()
    }

    fn python_version_with_source(&self, _file: File) -> &PythonVersionWithSource {
        &self.program_settings.python_version
    }

    fn rule_selection(&self, _file: File) -> &RuleSelection {
        &self.rule_selection
    }

    fn lint_registry(&self) -> &LintRegistry {
        ty_python_semantic::default_lint_registry()
    }

    fn analysis_settings(&self, _file: File) -> &AnalysisSettings {
        &self.analysis_settings
    }

    fn dependency_metadata(&self, _file: File) -> Option<&DependencyMetadata> {
        None
    }

    fn verbose(&self) -> bool {
        false
    }

    fn is_open_file(&self, _file: File) -> bool {
        false
    }

    fn dyn_clone(&self) -> Box<dyn ty_python_semantic::Db> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests;
