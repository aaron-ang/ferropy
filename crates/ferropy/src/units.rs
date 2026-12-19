//! Find the parts of a rejected program that need the interpreter: each
//! top-level function with an error, each module's top level with a rejected
//! statement, and the code that depends on them.
//!
//! The runtime emitter's rules decide which units fall back when the
//! runtime runs the program. A mixed program, whose native code works on
//! `CPython`'s objects, keeps more units native: see [`mixed`].

mod bindings;
mod mixed;
mod references;
mod spread;

pub(crate) use self::mixed::{Mode, Placement, mixed};

use std::{collections::HashMap, fmt};

use ruff_python_ast::{Stmt, StmtFunctionDef};
use ruff_text_size::{Ranged, TextRange, TextSize};

use crate::diagnostics::Report;
use crate::program::Program;

/// Add a note to `report` for each part of the program that needs the
/// interpreter, given the program's errors in `report` and the ranges where
/// the emitter failed without reporting an error. The program must parse:
/// parser recovery invents statements that no unit runs.
pub(crate) fn report(program: &Program, report: &mut Report, silenced: &[(usize, TextRange)]) {
    let (mut units, _) = classify(program, report, silenced, |_| true);
    spread::fall_back(&mut units, |_| true);
    for unit in units {
        let Some((reason, range)) = &unit.fallback else {
            continue;
        };
        let module = &program.modules[unit.module];
        let (anchor, cause, message) = match unit.function {
            Some(def) => (
                def.name.range(),
                (!matches!(reason, Reason::Rejected | Reason::Signature)).then_some(*range),
                format!("`{}` needs the interpreter: {reason}", def.name),
            ),
            None => (
                *range,
                None,
                format!(
                    "the top level of `{}` needs the interpreter: {reason}",
                    module.name
                ),
            ),
        };
        report.note(module.model.file(), anchor, cause, "fallback", message);
    }
}

/// How many units the program has: one for each top-level function and one
/// for each module's other top-level statements.
pub(crate) fn count(program: &Program) -> usize {
    program
        .modules
        .iter()
        .map(|module| {
            let suite = module.parsed.suite();
            1 + suite
                .iter()
                .filter(|stmt| matches!(stmt, Stmt::FunctionDef(_)))
                .count()
        })
        .sum()
}

// Split the program into units, with the errors whose code `seeds` accepts
// and the references between them.
fn classify<'a>(
    program: &'a Program,
    report: &Report,
    silenced: &[(usize, TextRange)],
    seeds: impl Fn(&str) -> bool,
) -> (Vec<Unit<'a>>, Layout) {
    let mut units = Vec::new();
    let mut layout = Layout::default();
    for (index, module) in program.modules.iter().enumerate() {
        for stmt in module.parsed.suite() {
            if let Stmt::FunctionDef(def) = stmt {
                layout
                    .functions
                    .insert((index, def.name.start()), units.len());
                units.push(Unit::new(index, Some(def)));
            }
        }
        layout.tops.push(units.len());
        units.push(Unit::new(index, None));
    }

    for (index, module) in program.modules.iter().enumerate() {
        for (range, code) in report.errors(module.model.file()) {
            if seeds(code) {
                units[layout.unit(program, index, range)].errors.push(range);
            }
        }
    }
    for &(index, range) in silenced {
        units[layout.unit(program, index, range)]
            .failures
            .push(range);
    }
    for unit in &mut units {
        unit.errors
            .sort_by_key(|range| (range.start(), range.end()));
        unit.failures
            .sort_by_key(|range| (range.start(), range.end()));
    }

    let (owners, bindings) = bindings::owners(program, &layout);
    references::collect(program, &mut units, &layout, &owners, &bindings);
    (units, layout)
}

/// The unit of each top-level statement.
#[derive(Default)]
struct Layout {
    /// Each top-level function's unit, by module and name start.
    functions: HashMap<(usize, TextSize), usize>,
    /// Each module's top-level unit.
    tops: Vec<usize>,
}

impl Layout {
    fn statement(&self, module: usize, stmt: &Stmt) -> usize {
        match stmt {
            Stmt::FunctionDef(def) => self.functions[&(module, def.name.start())],
            _ => self.tops[module],
        }
    }

    // The unit of the top-level statement holding `range`.
    fn unit(&self, program: &Program, module: usize, range: TextRange) -> usize {
        let suite = program.modules[module].parsed.suite();
        suite
            .iter()
            .find(|stmt| stmt.range().contains_range(range))
            .map_or(self.tops[module], |stmt| self.statement(module, stmt))
    }
}

/// A top-level function, or a module's other top-level statements, which
/// run natively or in the interpreter as a whole.
struct Unit<'a> {
    module: usize,
    function: Option<&'a StmtFunctionDef>,
    /// The unit's errors, in source order.
    errors: Vec<TextRange>,
    /// Where the emitter failed in the unit without an error, in source
    /// order.
    failures: Vec<TextRange>,
    references: Vec<Reference>,
    /// Why the unit needs the interpreter, and where.
    fallback: Option<(Reason, TextRange)>,
}

impl<'a> Unit<'a> {
    fn new(module: usize, function: Option<&'a StmtFunctionDef>) -> Self {
        Self {
            module,
            function,
            errors: Vec::new(),
            failures: Vec::new(),
            references: Vec::new(),
            fallback: None,
        }
    }
}

/// Code in one unit that depends on another unit.
struct Reference {
    target: usize,
    kind: Kind,
    /// The name as the referring code spells it.
    name: String,
    range: TextRange,
    /// The code through which the target may bind the name, such as a `*`
    /// import, if the target is not known to bind it.
    star: Option<String>,
}

#[derive(Clone, Copy)]
enum Kind {
    /// Calls a function.
    Call,
    /// Uses a function as a value.
    Use,
    /// Reads a global that the target binds.
    Read,
    /// Binds a global that the target also binds.
    Write,
}

enum Reason {
    Rejected,
    Failed,
    Signature,
    Depends(Kind, String),
    Star(Kind, String, String),
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected => f.write_str("it has an error"),
            Self::Failed => f.write_str("the emitter failed on a statement in it"),
            Self::Signature => f.write_str("the emitter failed on its signature"),
            Self::Star(kind, name, import) => {
                let verb = match kind {
                    Kind::Call => "calls",
                    Kind::Use => "uses",
                    Kind::Read => "reads",
                    Kind::Write => "binds",
                };
                write!(f, "it {verb} `{name}`, which `{import}` may bind")
            }
            Self::Depends(Kind::Call, name) => {
                write!(f, "it calls `{name}`, which needs the interpreter")
            }
            Self::Depends(Kind::Use, name) => {
                write!(f, "it uses `{name}`, which needs the interpreter")
            }
            Self::Depends(Kind::Read, name) => {
                write!(f, "it reads `{name}`, which code in the interpreter binds")
            }
            Self::Depends(Kind::Write, name) => {
                write!(
                    f,
                    "it binds `{name}`, which code in the interpreter also binds"
                )
            }
        }
    }
}

#[cfg(test)]
mod tests;
