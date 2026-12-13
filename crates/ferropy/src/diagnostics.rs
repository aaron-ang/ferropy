//! Collect type errors in source order, independent of the visitor's traversal order.

use std::{collections::BTreeSet, error::Error, fmt};

use ruff_db::{
    Db as SourceDb,
    diagnostic::{Span, UnifiedFile},
    files::File,
    source,
    system::SystemPath,
};
use ruff_text_size::{TextRange, TextSize};
use ty_python_semantic::SemanticModel;

// Include the end offset so nested expressions starting at the same position
// survive deduplication, even if their types and diagnostic codes agree.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Finding {
    path: String,
    start: TextSize,
    end: TextSize,
    code: String,
    message: String,
    position: String,
}

#[derive(Debug, Default)]
pub(crate) struct Report(BTreeSet<Finding>);

pub(crate) fn position(db: &dyn SourceDb, file: File, offset: TextSize) -> String {
    let text = source::source_text(db, file);
    let pos = source::line_index(db, file).line_column(offset, text.as_str());
    format!("{}:{}", pos.line, pos.column)
}

impl Report {
    pub(crate) fn from_ty(model: &SemanticModel, path: &SystemPath) -> Self {
        let mut report = Self::default();
        let db = model.db();
        for diagnostic in db.check_file(model.file()) {
            let span = diagnostic.primary_span();
            let range = span.as_ref().and_then(Span::range).unwrap_or_default();
            let start = range.start();
            let (path, position) = match span.as_ref().map(Span::file) {
                Some(UnifiedFile::Ty(file)) if *file != model.file() => (
                    file.path(db).as_str().to_owned(),
                    position(db, *file, start),
                ),
                Some(UnifiedFile::Ruff(file)) => {
                    let pos = file.index().line_column(start, file.source_text());
                    (
                        file.name().to_owned(),
                        format!("{}:{}", pos.line, pos.column),
                    )
                }
                _ => (path.to_string(), position(db, model.file(), start)),
            };
            report.0.insert(Finding {
                path,
                start,
                end: range.end(),
                position,
                code: diagnostic.id().to_string(),
                message: diagnostic.headline_message().to_owned(),
            });
        }
        report
    }

    pub(crate) fn add(
        &mut self,
        model: &SemanticModel,
        path: &SystemPath,
        range: TextRange,
        code: &str,
        message: String,
    ) {
        self.0.insert(Finding {
            path: path.to_string(),
            start: range.start(),
            end: range.end(),
            position: position(model.db(), model.file(), range.start()),
            code: code.to_owned(),
            message,
        });
    }

    pub(crate) fn check(self) -> Result<(), Self> {
        if self.0.is_empty() { Ok(()) } else { Err(self) }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, finding) in self.0.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            write!(
                f,
                "{}:{}: {}: {}",
                finding.path, finding.position, finding.code, finding.message
            )?;
        }
        Ok(())
    }
}

impl Error for Report {}
