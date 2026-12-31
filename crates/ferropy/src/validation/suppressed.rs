//! Find the type errors that comments such as `# type: ignore` keep ty from
//! reporting.

use std::collections::HashSet;

use ruff_db::{
    diagnostic::Diagnostic,
    files,
    source::{self, SourceText},
};
use ruff_diagnostics::SourceMap;
use ruff_python_ast::{
    CmpOp, Expr, Stmt,
    token::TokenKind,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::SemanticModel;

use crate::{
    analysis,
    db::TranspilerDb,
    diagnostics::Report,
    program::{Module, Program},
    syntax::Unsupported,
};

/// Report the errors in `program` that a comment suppresses.
///
/// ty drops such an error and only records that something used the comment, so
/// a second database checks the modules without their comments.
pub(super) fn check(program: &Program, db: &TranspilerDb, report: &mut Report) {
    let commented: Vec<_> = program
        .modules
        .iter()
        .filter_map(|module| Some((module, without_comments(module)?)))
        .collect();
    if commented.is_empty() {
        return;
    }
    let mut unsuppressed = db.fresh();
    let mut files = Vec::new();
    for (module, text) in commented {
        let path = module.model.file().path(db).as_system_path();
        let file = path
            .and_then(|path| files::system_path_to_file(&unsuppressed, path).ok())
            .expect("the modules of a program are on disk");
        unsuppressed.replace(file, text);
        files.push((module, file));
    }
    for (module, file) in files {
        let original = module.model.file();
        let reported = Report::from_ty(&module.model);
        let reported: HashSet<_> = reported
            .errors(original)
            .map(|(range, error)| (range, error.id()))
            .collect();
        let raising = Raising::in_module(module);
        for (range, error) in Report::from_check(&unsuppressed, file).errors(file) {
            if reported.contains(&(range, error.id())) || raising.covers(range, error) {
                continue;
            }
            let construct = format!("suppressing the type error `{}`", error.id().as_str());
            let message = Unsupported::new(construct, false).message();
            report.add(original, range, "unsupported-syntax", message);
        }
    }
}

// The operations of a module that raise `TypeError` in the runtime when an
// operand has the wrong type, so that no value of a wrong type gets further.
#[derive(Default)]
struct Raising {
    lookups: HashSet<TextRange>,
    items: HashSet<TextRange>,
    arguments: HashSet<TextRange>,
}

impl Raising {
    fn in_module(module: &Module) -> Self {
        let mut finder = Finder {
            model: &module.model,
            found: Self::default(),
        };
        finder.visit_body(module.parsed.suite());
        finder.found
    }

    fn covers(&self, range: TextRange, error: &Diagnostic) -> bool {
        let message = error.concise_message().to_string();
        match error.id().as_str() {
            "unsupported-operator" => self.lookups.contains(&range),
            // ty marks the whole assignment when the item has the wrong type,
            // and the target when the object takes no items.
            "invalid-assignment" | "not-subscriptable" => self.items.contains(&range),
            "invalid-argument-type" => {
                self.arguments.contains(&range)
                    || message.starts_with("Argument expression after ** must be a mapping")
            }
            // The program reaches these through the runtime, which checks their
            // results.
            "incompatible-method-override" => {
                message.contains("incompatible with `object.")
                    || message.starts_with("Invalid `__hash__` definition")
            }
            _ => false,
        }
    }
}

struct Finder<'m, 'db> {
    model: &'m SemanticModel<'db>,
    found: Raising,
}

impl<'a> Visitor<'a> for Finder<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        // For other statements, such as an augmented assignment, ty also marks
        // only the target when the item has the wrong type.
        let targets = match stmt {
            Stmt::Assign(assign) => assign.targets.as_slice(),
            Stmt::Delete(delete) => delete.targets.as_slice(),
            _ => &[],
        };
        let items = targets.iter().filter(|target| target.is_subscript_expr());
        self.found.items.extend(items.map(Ranged::range));
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Compare(compare)
                if matches!(compare.ops.as_ref(), [CmpOp::In | CmpOp::NotIn]) =>
            {
                self.found.lookups.insert(compare.range());
            }
            Expr::Call(call) => {
                let calls = |name| analysis::builtin(self.model, &call.func, name);
                let checked = if calls("len") {
                    call.arguments.args.first()
                } else if calls("ExceptionGroup") || calls("BaseExceptionGroup") {
                    call.arguments.args.get(1)
                } else {
                    None
                };
                self.found.arguments.extend(checked.map(Ranged::range));
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}

// The source of `module` with blanks for its comments, which keeps every
// position, or `None` if no comment can suppress an error.
fn without_comments(module: &Module) -> Option<SourceText> {
    let source = source::source_text(module.model.db(), module.model.file());
    let comments: Vec<TextRange> = module
        .parsed
        .tokens(module.model.db())
        .iter()
        .filter(|token| token.kind() == TokenKind::Comment)
        .map(Ranged::range)
        .collect();
    if !comments
        .iter()
        .any(|&range| source[range].contains("ignore"))
    {
        return None;
    }
    let mut text = source.as_str().to_owned();
    for range in comments {
        text.replace_range(range.to_std_range(), &" ".repeat(range.len().to_usize()));
    }
    Some(source.with_text(text, &SourceMap::default()))
}
