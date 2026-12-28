//! Decide how each unit of a mixed program runs.
//!
//! In a mixed program, native code works on the interpreter's own objects,
//! so it reads globals from the live module dict and calls other code
//! through the objects Python sees. A unit therefore runs from source only
//! if ty cannot prove its types or the native emitter cannot emit it, and
//! only the first spreads, and only through calls and uses of functions:
//! code that calls a function ty proves gets the values ty promises
//! whichever way that function runs. Reads and writes of globals do not
//! spread. Native code reads each global from the live dict, whoever binds
//! it, and its arms check each operand's type at run time, so a value that
//! unproven code binds takes the generic arm when ty's type is wrong.

use ruff_python_ast::{StmtClassDef, StmtFunctionDef};
use ruff_text_size::TextRange;

use super::{Kind, Reason, classify, spread};
use crate::diagnostics::Report;
use crate::program::Program;

/// Errors that only say what the runtime emitter or its runtime cannot do.
/// Their code may still be proven, so whether it runs natively is up to the
/// native emitter.
const RUNTIME_ONLY: &[&str] = &[
    "import-cycle",
    "possibly-unbound",
    "t-string",
    "unsupported-class",
    "unsupported-operation",
    "unsupported-syntax",
    "unsupported-type",
    "unsupported-union",
];

/// How a unit of a mixed program runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Natively.
    Native,
    /// From source, because the native emitter cannot emit the construct
    /// named, at the range given, though ty proves the unit's types.
    Proven(TextRange, String),
    /// From source, because ty cannot prove the unit's types, for the reason
    /// given at the range given.
    Unproven(TextRange, String),
}

/// A top-level function, a method of a top-level class, or a module's other
/// top-level statements, and how it runs.
pub(crate) struct Placement<'a> {
    /// The module's index in the program.
    pub(crate) module: usize,
    /// The function, or `None` for the module's top level.
    pub(crate) function: Option<&'a StmtFunctionDef>,
    /// The class whose method `function` is.
    pub(crate) class: Option<&'a StmtClassDef>,
    pub(crate) mode: Mode,
}

/// Place each unit of `program`, given its errors in `report` and where the
/// native emitter found a type it cannot prove, `dynamic`, or a construct
/// it cannot emit, `blocked`. The program must parse.
///
/// Where the runtime emitter failed without an error does not count: such
/// a failure says only what the runtime emitter cannot do, often on the
/// value of a type it has no Rust type for, which native code handles as
/// an object.
///
/// A decorator runs with the enclosing top level, and whatever it returns
/// calls the function itself, so it does not decide how the function runs.
/// It does decide what the decorated name holds, so code that uses the name
/// falls back with the decorator.
///
/// Units come in program order: each module's functions and methods, then
/// its top level.
pub(crate) fn mixed<'a>(
    program: &'a Program,
    report: &Report,
    dynamic: &[(usize, TextRange)],
    blocked: &[(usize, TextRange, String)],
) -> Vec<Placement<'a>> {
    let (mut units, layout) = classify(program, report, dynamic, true, |code| {
        !RUNTIME_ONLY.contains(&code)
    });
    let spreads = |kind| matches!(kind, Kind::Call | Kind::Use);
    spread::fall_back(&mut units, spreads);
    let fallbacks = spread::undecorated(&mut units, spreads);
    let mut proven: Vec<Option<(TextRange, String)>> = vec![None; units.len()];
    for (module, range, construct) in blocked {
        let unit = layout.unit(program, *module, *range);
        let first = proven[unit]
            .as_ref()
            .is_none_or(|(known, _)| range.start() < known.start());
        if first {
            proven[unit] = Some((*range, construct.clone()));
        }
    }
    units
        .into_iter()
        .zip(fallbacks)
        .zip(proven)
        .map(|((unit, fallback), proven)| {
            let mode = match (fallback, proven) {
                (Some((reason, range)), _) => Mode::Unproven(range, reason.unproven()),
                (None, Some((range, construct))) => Mode::Proven(range, construct),
                (None, None) => Mode::Native,
            };
            Placement {
                module: unit.module,
                function: unit.function,
                class: unit.class,
                mode,
            }
        })
        .collect()
}

impl Reason {
    fn unproven(&self) -> String {
        match self {
            Self::Rejected => "ty cannot prove its types".to_owned(),
            Self::Failed | Self::Signature => "the emitter cannot prove its types".to_owned(),
            Self::Depends(..) | Self::Decorated(..) | Self::Star(..) => self.to_string(),
        }
    }
}
