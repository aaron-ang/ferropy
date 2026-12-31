//! Collect ty's diagnostics and the strict gate's findings in source order,
//! and render them with ty's own formatter.

use std::{
    env,
    error::Error,
    fmt,
    path::{Path, PathBuf},
};

use clap::ValueEnum;
use ruff_db::{
    Db as SourceDb,
    diagnostic::{
        Annotation, Diagnostic, DiagnosticId, DisplayDiagnosticConfig, FileResolver, Input,
        Severity, Span, UnifiedFile,
        render::{ConciseRenderer, FullRenderer, Renderer},
    },
    files::File,
    parsed, source,
    system::SystemPath,
};
use ruff_notebook::NotebookIndex;
use ruff_text_size::{TextRange, TextSize};
use ty_python_semantic::{Db, SemanticModel};

/// How a rejected program's diagnostics are printed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// ty's full format, with code frames and sub-diagnostics.
    #[default]
    Full,
    /// One `path:line:col: severity[code] message` line per diagnostic.
    Concise,
}

/// The rendered diagnostics of a program that cannot be transpiled.
#[derive(Debug)]
pub struct Rejection(String);

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for Rejection {}

#[derive(Debug, Default)]
pub(crate) struct Report(Vec<Diagnostic>);

pub(crate) fn position(db: &dyn SourceDb, file: File, offset: TextSize) -> String {
    let text = source::source_text(db, file);
    let pos = source::line_index(db, file).line_column(offset, text.as_str());
    format!("{}:{}", pos.line, pos.column)
}

impl Report {
    pub(crate) fn from_ty(model: &SemanticModel) -> Self {
        Self::from_check(model.db(), model.file())
    }

    pub(crate) fn from_check(db: &dyn Db, file: File) -> Self {
        Self(db.check_file(file))
    }

    pub(crate) fn invalid_syntax(model: &SemanticModel) -> Option<Self> {
        let db = model.db();
        let parsed = parsed::parsed_module(db, model.python_file()).load(db);
        (!parsed.has_valid_syntax()).then(|| Self::from_ty(model))
    }

    pub(crate) fn from_ty_all<'m, 'db: 'm>(
        models: impl IntoIterator<Item = &'m SemanticModel<'db>>,
    ) -> Self {
        let mut report = Self(Vec::new());
        for model in models {
            report.extend(Self::from_ty(model));
        }
        report
    }

    pub(crate) fn extend(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    pub(crate) fn ranges(&self, file: File) -> impl Iterator<Item = TextRange> {
        self.errors(file).map(|(range, _)| range)
    }

    pub(crate) fn errors(&self, file: File) -> impl Iterator<Item = (TextRange, &Diagnostic)> {
        self.0
            .iter()
            .filter(|diagnostic| diagnostic.severity() >= Severity::Error)
            .filter_map(move |diagnostic| {
                let span = diagnostic.primary_span()?;
                let range = (*span.file() == UnifiedFile::Ty(file))
                    .then(|| span.range())
                    .flatten()?;
                Some((range, diagnostic))
            })
    }

    pub(crate) fn add(
        &mut self,
        file: File,
        range: TextRange,
        code: &'static str,
        message: String,
    ) {
        let mut diagnostic = Diagnostic::new(DiagnosticId::lint(code), Severity::Error, message);
        diagnostic.annotate(Annotation::primary(Span::from(file).with_range(range)));
        self.0.push(diagnostic);
    }

    pub(crate) fn error(&mut self, code: &'static str, message: String) {
        self.0.push(Diagnostic::new(
            DiagnosticId::lint(code),
            Severity::Error,
            message,
        ));
    }

    // Add a note, which explains the errors without rejecting anything. The
    // full format also marks the `cause` range.
    pub(crate) fn note(
        &mut self,
        file: File,
        range: TextRange,
        cause: Option<TextRange>,
        code: &'static str,
        message: String,
    ) {
        let mut diagnostic = Diagnostic::new(DiagnosticId::lint(code), Severity::Info, message);
        diagnostic.annotate(Annotation::primary(Span::from(file).with_range(range)));
        if let Some(cause) = cause {
            diagnostic.annotate(Annotation::secondary(Span::from(file).with_range(cause)));
        }
        self.0.push(diagnostic);
    }

    // Fail on errors only. Warnings, such as unused suppression comments,
    // are shown alongside errors but do not reject a program.
    pub(crate) fn check(self) -> Result<(), Self> {
        if self
            .0
            .iter()
            .any(|diagnostic| diagnostic.severity() >= Severity::Error)
        {
            Err(self)
        } else {
            Ok(())
        }
    }

    // Sort info notes after the problems they explain, then by the printed path
    // and position, independent of the order checks ran in.
    // Ranges include the end offset, so nested expressions starting at the
    // same position survive deduplication.
    pub(crate) fn render(
        mut self,
        db: &dyn SourceDb,
        file: File,
        path: &SystemPath,
        format: OutputFormat,
    ) -> Rejection {
        let resolver = &Resolver {
            db,
            file,
            path: path.as_str(),
            cwd: env::current_dir().unwrap_or_default(),
        };
        let key = |diagnostic: &Diagnostic| {
            let span = diagnostic.primary_span();
            (
                diagnostic.severity() == Severity::Info,
                span.as_ref().map(|span| match span.file() {
                    UnifiedFile::Ty(file) => resolver.relative(*file),
                    UnifiedFile::Ruff(file) => file.name().to_owned(),
                }),
                span.as_ref()
                    .and_then(Span::range)
                    .map(|range| (range.start(), range.end())),
                diagnostic.id().to_string(),
                diagnostic.concise_message().to_string(),
            )
        };
        self.0.sort_by_cached_key(key);
        self.0.dedup_by(|a, b| key(a) == key(b));
        let config = DisplayDiagnosticConfig::new("ferropy");
        let text = fmt::from_fn(|f| match format {
            OutputFormat::Full => FullRenderer::new(resolver, &config).render(f, &self.0),
            OutputFormat::Concise => ConciseRenderer::new(resolver, &config).render(f, &self.0),
        });
        Rejection(text.to_string())
    }
}

// Print the checked file by the path the user gave, and every path relative
// to the working directory when it is inside it, as ty does. The database's
// own resolver uses the canonical path and the source root.
struct Resolver<'a> {
    db: &'a dyn SourceDb,
    file: File,
    path: &'a str,
    cwd: PathBuf,
}

impl Resolver<'_> {
    fn relative(&self, file: File) -> String {
        let path = Path::new(self.path(file));
        path.strip_prefix(&self.cwd)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    }
}

impl FileResolver for Resolver<'_> {
    fn path(&self, file: File) -> &str {
        if file == self.file {
            self.path
        } else {
            file.path(self.db).as_str()
        }
    }

    fn input(&self, file: File) -> Input {
        self.db.input(file)
    }

    fn notebook_index(&self, file: &UnifiedFile) -> Option<NotebookIndex> {
        match file {
            UnifiedFile::Ty(_) => self.db.notebook_index(file),
            UnifiedFile::Ruff(_) => None,
        }
    }

    fn is_notebook(&self, file: &UnifiedFile) -> bool {
        match file {
            UnifiedFile::Ty(_) => self.db.is_notebook(file),
            UnifiedFile::Ruff(_) => false,
        }
    }

    fn current_directory(&self) -> &Path {
        &self.cwd
    }
}
