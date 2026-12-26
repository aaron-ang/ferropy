//! Find the imports in the examples that `doctest` runs from docstrings,
//! which no import statement of the module names.

use std::{borrow::Cow, iter, mem, slice};

use ruff_python_ast::{
    Expr, PythonVersion, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};

use crate::analysis::dead::Dead;

/// Whether `body` imports `doctest` where it runs, which a program needs to
/// run its doctest examples.
pub(crate) fn runs(body: &[Stmt], dead: &Dead) -> bool {
    let doctest = |name: &str| name.split('.').next() == Some("doctest");
    super::runtime_imports(body, dead)
        .into_iter()
        .any(|(stmt, _)| match stmt {
            Stmt::Import(import) => import.names.iter().any(|alias| doctest(&alias.name)),
            Stmt::ImportFrom(import) => {
                import.level == 0 && import.module.as_deref().is_some_and(doctest)
            }
            _ => false,
        })
}

/// Return the import statements of the doctest examples in the docstrings
/// that `doctest` finds from `body`, outside its `dead` code, on Python
/// `version`: the module's, those of the functions and classes in its
/// namespace and, recursively, in theirs, and the strings in its `__test__`
/// dictionary. Each comes with the range of its docstring. An example that
/// does not parse is skipped, as `doctest` reports it only when it runs.
pub(crate) fn imports(
    body: &[Stmt],
    dead: &Dead,
    version: PythonVersion,
) -> Vec<(Stmt, TextRange)> {
    struct Docstrings<'a, 'd> {
        dead: &'d Dead,
        version: PythonVersion,
        found: Vec<(Cow<'a, str>, TextRange)>,
        // The bindings of the module's `__test__`, any of which may run.
        tests: Vec<&'a Expr>,
        in_class: bool,
    }
    impl<'a> Docstrings<'a, '_> {
        fn docstring(&mut self, body: &'a [Stmt]) {
            if let Some(Stmt::Expr(stmt)) = body.first()
                && let Expr::StringLiteral(literal) = &*stmt.value
            {
                let doc = literal.value.to_str();
                let doc = if self.version >= PythonVersion::PY313 {
                    Cow::Owned(clean(doc))
                } else {
                    Cow::Borrowed(doc)
                };
                self.found.push((doc, literal.range()));
            }
        }

        fn bind(&mut self, targets: &[Expr], value: &'a Expr) {
            let tests = targets
                .iter()
                .any(|target| matches!(target, Expr::Name(name) if name.id == "__test__"));
            if tests && !self.in_class {
                self.tests.push(value);
            }
        }
    }
    impl<'a> Visitor<'a> for Docstrings<'a, '_> {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            if self.dead.contains(stmt.range()) {
                return;
            }
            match stmt {
                // A function's body defines nothing in a namespace.
                Stmt::FunctionDef(function) => self.docstring(&function.body),
                Stmt::ClassDef(class) => {
                    self.docstring(&class.body);
                    let in_class = mem::replace(&mut self.in_class, true);
                    visitor::walk_stmt(self, stmt);
                    self.in_class = in_class;
                }
                Stmt::Assign(assign) => self.bind(&assign.targets, &assign.value),
                Stmt::AnnAssign(assign) => {
                    if let Some(value) = &assign.value {
                        self.bind(slice::from_ref(&assign.target), value);
                    }
                }
                _ => visitor::walk_stmt(self, stmt),
            }
        }

        // Expressions hold no docstrings.
        fn visit_expr(&mut self, _: &'a Expr) {}
    }
    let mut docstrings = Docstrings {
        dead,
        version,
        found: Vec::new(),
        tests: Vec::new(),
        in_class: false,
    };
    docstrings.docstring(body);
    docstrings.visit_body(body);
    // The compiler leaves these strings as they are.
    for tests in mem::take(&mut docstrings.tests) {
        let Expr::Dict(dict) = tests else {
            continue;
        };
        for item in &dict.items {
            if let Expr::StringLiteral(literal) = &item.value {
                docstrings
                    .found
                    .push((Cow::Borrowed(literal.value.to_str()), literal.range()));
            }
        }
    }
    let mut found = Vec::new();
    for (doc, range) in docstrings.found {
        for example in examples(&doc) {
            let Ok(parsed) = ruff_python_parser::parse_module(&example) else {
                continue;
            };
            found.extend(
                super::runtime_imports(parsed.suite(), &Dead::in_example(parsed.suite()))
                    .into_iter()
                    .map(|(stmt, _)| (stmt.clone(), range)),
            );
        }
    }
    found
}

/// Return the source of each example in `doc`, as `doctest.DocTestParser`
/// reads it, or none if `doctest` rejects the docstring.
fn examples(doc: &str) -> Vec<String> {
    let doc = expand_tabs(doc);
    let lines: Vec<&str> = doc.lines().collect();
    let mut examples = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let indent = line.len() - line.trim_start_matches(' ').len();
        index += 1;
        if !line[indent..].starts_with(">>>") {
            continue;
        }
        let mut source = vec![line];
        while let Some(next) = lines.get(index)
            && next.trim_start_matches(' ').starts_with("...")
        {
            source.push(next);
            index += 1;
        }
        let mut want = Vec::new();
        while let Some(next) = lines.get(index)
            && !next.trim_start_matches(' ').is_empty()
            && !next.trim_start_matches(' ').starts_with(">>>")
        {
            want.push(*next);
            index += 1;
        }
        let prefix = " ".repeat(indent);
        // A prompt needs a space or the end of the line after it, and every
        // line of the example needs the first line's indentation.
        let prompted = source.iter().all(|line| {
            line.as_bytes()
                .get(indent + 3)
                .is_none_or(|&byte| byte == b' ')
        });
        let continued = format!("{prefix}.");
        if !prompted
            || !source[1..].iter().all(|line| line.starts_with(&continued))
            || !want.iter().all(|line| line.starts_with(&prefix))
        {
            return Vec::new();
        }
        let lines: Vec<&str> = source
            .iter()
            .map(|line| line.get(indent + 4..).unwrap_or_default())
            .collect();
        let example = lines.join("\n");
        match skipped(&example) {
            None => return Vec::new(),
            Some(true) => {}
            Some(false) => examples.push(example),
        }
    }
    examples
}

/// Whether the last `SKIP` among the option directives of `source`, the
/// comments that `doctest` matches with `#\s*doctest:\s*([^\n'"]*)$`,
/// enables it, or `None` if `doctest` rejects the directives: an option
/// without a sign, or options on an example that is blank or a comment. An
/// option name can be registered as the program runs, so any name passes.
fn skipped(source: &str) -> Option<bool> {
    let mut skip = false;
    let mut optioned = false;
    let mut rest = source;
    while let Some(at) = rest.find('#') {
        rest = &rest[at + 1..];
        let Some(options) = rest.trim_start().strip_prefix("doctest:") else {
            continue;
        };
        let options = options.trim_start();
        let (options, after) = options.split_once('\n').unwrap_or((options, ""));
        if options.contains(['\'', '"']) {
            continue;
        }
        for option in options.replace(',', " ").split_whitespace() {
            optioned = true;
            match option {
                "+SKIP" => skip = true,
                "-SKIP" => skip = false,
                _ if !option.starts_with(['+', '-']) => return None,
                _ => {}
            }
        }
        rest = after;
    }
    // `doctest` matches `^[ ]*(#.*)?$` from the start of the source.
    let line = source.strip_suffix('\n').unwrap_or(source);
    let commented = !line.contains('\n') && {
        let line = line.trim_start_matches(' ');
        line.is_empty() || line.starts_with('#')
    };
    (!(optioned && commented)).then_some(skip)
}

// The docstring the compiler stores since Python 3.13, which strips the
// first line's leading spaces and the other lines' common indentation.
fn clean(doc: &str) -> String {
    let doc = expand_tabs(doc);
    let (first, rest) = doc.split_once('\n').unwrap_or((&doc, ""));
    let margin = rest
        .split('\n')
        .filter(|line| !line.trim_start_matches(' ').is_empty())
        .map(|line| line.len() - line.trim_start_matches(' ').len())
        .min()
        .unwrap_or(0);
    let mut cleaned = first.trim_start_matches(' ').to_owned();
    if doc.contains('\n') {
        for line in rest.split('\n') {
            cleaned.push('\n');
            let indent = line.len() - line.trim_start_matches(' ').len();
            cleaned.push_str(&line[indent.min(margin)..]);
        }
    }
    cleaned
}

// `str.expandtabs`, which `doctest` applies to the docstring first.
fn expand_tabs(text: &str) -> String {
    let mut expanded = String::with_capacity(text.len());
    let mut column = 0;
    for character in text.chars() {
        match character {
            '\t' => {
                let spaces = 8 - column % 8;
                expanded.extend(iter::repeat_n(' ', spaces));
                column += spaces;
            }
            '\n' | '\r' => {
                expanded.push(character);
                column = 0;
            }
            _ => {
                expanded.push(character);
                column += 1;
            }
        }
    }
    expanded
}

#[cfg(test)]
mod tests;
