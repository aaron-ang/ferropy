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

use ruff_python_ast::{Stmt, StmtClassDef, StmtFunctionDef, visitor::Visitor};
use ruff_text_size::{Ranged, TextRange, TextSize};

use crate::diagnostics::Report;
use crate::program::Program;

/// Add a note to `report` for each part of the program that needs the
/// interpreter, given the program's errors in `report` and the ranges where
/// the emitter failed without reporting an error. The program must parse:
/// parser recovery invents statements that no unit runs.
pub(crate) fn report_strict(
    program: &Program,
    report: &mut Report,
    silenced: &[(usize, TextRange)],
) {
    let (mut units, _) = classify(program, report, silenced, false, |_| true);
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

/// Report the source units selected by the mixed emitter's placement plan.
pub(crate) fn report(program: &Program, report: &mut Report, placements: &[Placement<'_>]) {
    for placement in placements {
        let (range, reason) = match &placement.mode {
            Mode::Native => continue,
            Mode::Proven(range, reason) | Mode::Unproven(range, reason) => (*range, reason),
        };
        let module = &program.modules[placement.module];
        let (anchor, label) = match (placement.function, placement.class) {
            (Some(def), Some(class)) => {
                (def.name.range(), format!("`{}.{}`", class.name, def.name))
            }
            (Some(def), None) => (def.name.range(), format!("`{}`", def.name)),
            (None, _) => (range, format!("the top level of `{}`", module.name)),
        };
        report.note(
            module.model.file(),
            anchor,
            (!range.is_empty() && range != anchor).then_some(range),
            "fallback",
            format!("{label} needs the interpreter: {reason}"),
        );
    }
}

/// How many units a mixed build of the program has: one for each top-level
/// function, one for each method of a top-level class and one for each
/// module's other top-level statements.
pub(crate) fn count(program: &Program) -> usize {
    program
        .modules
        .iter()
        .map(|module| 1 + functions(module.parsed.suite()).count())
        .sum()
}

fn classify<'a>(
    program: &'a Program,
    report: &Report,
    silenced: &[(usize, TextRange)],
    methods: bool,
    seeds: impl Fn(&str) -> bool,
) -> (Vec<Unit<'a>>, Layout) {
    let mut units = Vec::new();
    let mut layout = Layout {
        methods,
        ..Layout::default()
    };
    for (index, module) in program.modules.iter().enumerate() {
        for stmt in module.parsed.suite() {
            match stmt {
                Stmt::FunctionDef(def) => {
                    layout
                        .functions
                        .insert((index, def.name.start()), units.len());
                    units.push(Unit::new(index, Some(def), None));
                }
                Stmt::ClassDef(class) if methods => {
                    for def in self::methods(class) {
                        layout
                            .functions
                            .insert((index, def.name.start()), units.len());
                        units.push(Unit::new(index, Some(def), Some(class)));
                    }
                }
                _ => {}
            }
        }
        layout.tops.push(units.len());
        units.push(Unit::new(index, None, None));
    }

    for (index, module) in program.modules.iter().enumerate() {
        for (range, error) in report.errors(module.model.file()) {
            if seeds(error.id().as_str()) {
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

/// The functions of `suite` that can run natively: each top-level function,
/// and each method of a top-level class with its class.
pub(crate) fn functions(
    suite: &[Stmt],
) -> impl Iterator<Item = (&StmtFunctionDef, Option<&StmtClassDef>)> {
    suite.iter().flat_map(|stmt| {
        let (def, class) = match stmt {
            Stmt::FunctionDef(def) => (Some(def), None),
            Stmt::ClassDef(class) => (None, Some(class)),
            _ => (None, None),
        };
        def.map(|def| (def, None)).into_iter().chain(
            class
                .into_iter()
                .flat_map(|class| methods(class).map(move |def| (def, Some(class)))),
        )
    })
}

/// The functions in a class's body, which are its methods, as Python binds
/// each `def` there.
pub(crate) fn methods(class: &StmtClassDef) -> impl Iterator<Item = &StmtFunctionDef> {
    class.body.iter().filter_map(Stmt::as_function_def_stmt)
}

#[derive(Default)]
struct Layout {
    functions: HashMap<(usize, TextSize), usize>,
    tops: Vec<usize>,
    methods: bool,
}

impl Layout {
    fn unit(&self, program: &Program, module: usize, range: TextRange) -> usize {
        let suite = program.modules[module].parsed.suite();
        let Some(stmt) = suite.iter().find(|stmt| stmt.range().contains_range(range)) else {
            return self.tops[module];
        };
        match stmt {
            Stmt::FunctionDef(def) => self.functions[&(module, def.name.start())],
            Stmt::ClassDef(class) if self.methods => methods(class)
                .find(|def| def.range().contains_range(range))
                .map_or(self.tops[module], |def| {
                    self.functions[&(module, def.name.start())]
                }),
            _ => self.tops[module],
        }
    }

    fn pieces<'a>(&self, module: usize, suite: &'a [Stmt]) -> Vec<(usize, Piece<'a>)> {
        let mut pieces = Vec::new();
        for stmt in suite {
            match stmt {
                Stmt::FunctionDef(def) => {
                    let unit = self.functions[&(module, def.name.start())];
                    pieces.push((unit, Piece::Statement(stmt)));
                }
                Stmt::ClassDef(class) if self.methods => {
                    pieces.push((self.tops[module], Piece::Class(stmt, class)));
                    for method in &class.body {
                        if let Stmt::FunctionDef(def) = method {
                            let unit = self.functions[&(module, def.name.start())];
                            pieces.push((unit, Piece::Statement(method)));
                        }
                    }
                }
                _ => pieces.push((self.tops[module], Piece::Statement(stmt))),
            }
        }
        pieces
    }
}

#[derive(Clone, Copy)]
enum Piece<'a> {
    /// A whole statement.
    Statement(&'a Stmt),
    /// A class statement without its methods, which are units of their own.
    Class(&'a Stmt, &'a StmtClassDef),
}

impl<'a> Piece<'a> {
    fn stmt(self) -> &'a Stmt {
        match self {
            Self::Statement(stmt) | Self::Class(stmt, _) => stmt,
        }
    }

    fn visit(self, visitor: &mut impl Visitor<'a>) {
        match self {
            Self::Statement(stmt) => visitor.visit_stmt(stmt),
            Self::Class(_, class) => {
                for decorator in &class.decorator_list {
                    visitor.visit_decorator(decorator);
                }
                if let Some(type_params) = &class.type_params {
                    visitor.visit_type_params(type_params);
                }
                if let Some(arguments) = &class.arguments {
                    visitor.visit_arguments(arguments);
                }
                for stmt in &class.body {
                    if !stmt.is_function_def_stmt() {
                        visitor.visit_stmt(stmt);
                    }
                }
            }
        }
    }
}

/// A top-level function, a method of a top-level class, or a module's other
/// top-level statements, which run natively or in the interpreter as a
/// whole.
struct Unit<'a> {
    module: usize,
    function: Option<&'a StmtFunctionDef>,
    class: Option<&'a StmtClassDef>,
    /// The unit's errors, in source order.
    errors: Vec<TextRange>,
    /// Where the emitter failed in the unit without an error, in source
    /// order.
    failures: Vec<TextRange>,
    references: Vec<Reference>,
    fallback: Option<(Reason, TextRange)>,
}

impl<'a> Unit<'a> {
    fn new(
        module: usize,
        function: Option<&'a StmtFunctionDef>,
        class: Option<&'a StmtClassDef>,
    ) -> Self {
        Self {
            module,
            function,
            class,
            errors: Vec::new(),
            failures: Vec::new(),
            references: Vec::new(),
            fallback: None,
        }
    }
}

struct Reference {
    target: usize,
    kind: Kind,
    name: String,
    range: TextRange,
    /// The code through which the target may bind the name, such as a `*`
    /// import, if the target is not known to bind it.
    star: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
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

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Call => "calls",
            Self::Use => "uses",
            Self::Read => "reads",
            Self::Write => "binds",
        })
    }
}

enum Reason {
    Rejected,
    Failed,
    Signature,
    Depends(Kind, String),
    /// Uses a function whose decorator falls back.
    Decorated(Kind, String),
    Star(Kind, String, String),
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected => f.write_str("it has an error"),
            Self::Failed => f.write_str("the emitter failed on a statement in it"),
            Self::Signature => f.write_str("the emitter failed on its signature"),
            Self::Star(kind, name, import) => {
                write!(f, "it {kind} `{name}`, which `{import}` may bind")
            }
            Self::Decorated(kind, name) => {
                write!(
                    f,
                    "it {kind} `{name}`, whose decorator needs the interpreter"
                )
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
