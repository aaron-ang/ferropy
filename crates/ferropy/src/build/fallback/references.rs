//! Compile the code that the watcher of a mixed program compares each new
//! function's code with.
//!
//! The interpreter that the program embeds compiles the source of each
//! module that ty checked as an import compiles the module's file, and
//! `marshal` writes the code of each native definition, which the binary
//! reads back at run time. A file edited since then compiles to other code,
//! which runs its source. Compiling at run time would repeat the compiler's
//! warnings about the source. `marshal` writes a format that only the same
//! release reads, and the build embeds the very interpreter that runs here.
//!
//! The same run finds each native body's operations in its code, where the
//! traceback entry of an exception that one raises points.

use std::{
    fmt::Write as _,
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context as _, Result, bail};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    cpython::{Candidate, ConstantUse, Module, Operand, Reference, Site, Span},
    python_version::Release,
};

// Compiled at the default optimization level, which is the interpreter's
// unless the environment or a flag asks for another. Code compiled at
// another level differs and runs its source. Warnings go unreported: the
// program reports them when it runs.
//
// A site's instruction gives the offset and the line of its traceback entry.
// An instruction's positions are `(line, column, end line, end column)`
// here, as the emitter sends spans. With no candidate to name one, the site
// takes the instruction whose positions most closely enclose its fallback,
// or else no instruction, which a traceback shows as the line alone. `dis`
// writes each constant's `repr`, which the limit on an `int`'s digits
// would stop for a long literal. A method's code is in its class body's
// code, so the search descends into every nested code object.
//
// Where a function ends in a loop or a condition, the `None` that it returns
// has the position of the iterable or the condition, so the search skips every
// `None`. An expression without a constant is computed instead.
const SCRIPT: &str = "\
import dis, json, marshal, sys, sysconfig
sys.set_int_max_str_digits(0)

def positions(instruction):
    p = instruction.positions
    return [p.lineno, p.col_offset, p.end_lineno, p.end_col_offset]

def find(instructions, candidate):
    if candidate[0] == 'at':
        _, span, family, nth = candidate
        found = [i for i in instructions if i.opname in family and positions(i) == span]
        return found[nth] if nth < len(found) else None
    _, first, last = candidate
    found = [
        i for i in instructions
        if i.opname == 'JUMP_BACKWARD' and i.positions.lineno is not None
        and first <= i.positions.lineno <= last
    ]
    return found[-1] if found else None

def encloses(instruction, span):
    p = positions(instruction)
    return None not in p and p[:2] <= span[:2] and p[2:] >= span[2:]

def constant_index(instructions, span, usage):
    if usage is None:
        return None
    exact = [i for i in instructions if positions(i) == span]
    constants = {'LOAD_CONST', 'RETURN_CONST'}
    if usage[0] == 'text':
        found = {
            i.arg for i in instructions if i.opname in constants
            and type(i.argval) is str and i.argval == usage[1] and encloses(i, span)
        }
        return found.pop() if len(found) == 1 else None
    if usage[0] == 'value':
        exact = [i for i in exact if i.opname not in constants or i.argval is not None]
        values = [i for i in exact if i.opname not in {'RETURN_VALUE', 'NOP', 'RESUME', 'EXTENDED_ARG'}]
        return values[-1].arg if values and values[-1].opname in constants else None
    kind = frozenset if usage[0] == 'set' else tuple
    found = [
        i for i in exact if i.opname in constants and type(i.argval) is kind
        and (usage[0] != 'keys' or len(i.argval) == usage[1])
    ]
    return found[0].arg if len(found) == 1 else None

def place(code, sites):
    instructions = list(dis.get_instructions(code))
    placed = []
    for candidates, fallback, usage in sites:
        found = next(filter(None, (find(instructions, c) for c in candidates)), None)
        if found is None:
            enclosing = [i for i in instructions if encloses(i, fallback)]
            if enclosing:
                found = max(enclosing, key=lambda i: (positions(i)[:2], [-x for x in positions(i)[2:]]))
        if usage and usage[0] == 'free':
            index = code.co_freevars.index(usage[1])
        else:
            index = constant_index(instructions, fallback, usage)
        if found is None:
            placed.append([-1, fallback[0], index])
        else:
            placed.append([found.offset, found.positions.lineno, index])
    return placed

def codes(code):
    for const in code.co_consts:
        if isinstance(const, type(code)):
            yield const
            yield from codes(const)

sources, requested, optimize = json.loads(sys.stdin.buffer.read())
modules = [
    compile(source.encode(), path, 'exec', dont_inherit=True, optimize=optimize)
    for path, source in sources
]
references = []
for module, qualname, line, sites in requested:
    found = [
        code for code in codes(modules[module])
        if code.co_qualname == qualname and code.co_firstlineno == line
    ]
    if len(found) == 1:
        references.append([list(marshal.dumps(found[0])), place(found[0], sites)])
    else:
        references.append(None)
release = [*sys.version_info[:2], sysconfig.get_config_var('Py_GIL_DISABLED') == 1]
print(json.dumps([release, references]))
";

// An import of a module raises whatever its compilation raises.
const COMPILABLE: &str = "\
import json, sys

def compiles(path, source):
    try:
        compile(source.encode(), path, 'exec', dont_inherit=True)
    except Exception:
        return False
    return True

print(json.dumps([compiles(*module) for module in json.loads(sys.stdin.buffer.read())]))
";

type Report = (
    (u8, u8, bool),
    Vec<Option<(Vec<u8>, Vec<(i32, i32, Option<usize>)>)>>,
);

/// What the build compiles for the references of a mixed program.
pub(in crate::build) struct Compiled {
    /// The code of each reference, as `marshal.dumps` writes it.
    pub(in crate::build) codes: Vec<Vec<u8>>,
    /// Each reference's sites, as the Rust expression of an array of
    /// `ferropy_cpython::Site`.
    pub(in crate::build) sites: Vec<String>,
}

/// Report whether `executable` compiles the source of each of `modules`.
///
/// # Errors
///
/// Returns an error if the interpreter cannot run.
pub(in crate::build) fn compilable(executable: &Path, modules: &[Module]) -> Result<Vec<bool>> {
    let sources: Vec<_> = modules
        .iter()
        .map(|module| (module.path.as_str(), &module.source))
        .collect();
    let output = interpret(executable, COMPILABLE, &sources)?;
    serde_json::from_slice(&output)
        .with_context(|| format!("cannot read what {} reports", executable.display()))
}

/// The code of each of `references` to `modules`, as `marshal.dumps`
/// writes it with `executable`, the interpreter of `release`, and where
/// each of its sites is in it.
///
/// # Errors
///
/// Returns an error if the interpreter cannot run, is not `release`, or
/// cannot compile a module, or if a module defines no single code object
/// for a reference.
pub(in crate::build) fn compile(
    executable: &Path,
    release: Release,
    modules: &[Module],
    references: &[Reference],
) -> Result<Compiled> {
    compile_optimized(executable, release, modules, references, 0)
}

pub(in crate::build) fn compile_optimized(
    executable: &Path,
    release: Release,
    modules: &[Module],
    references: &[Reference],
    optimize: u8,
) -> Result<Compiled> {
    let sources: Vec<_> = modules
        .iter()
        .map(|module| (module.path.as_str(), &module.source))
        .collect();
    let requested: Vec<_> = references
        .iter()
        .map(|reference| {
            let sites: Vec<_> = reference.sites.iter().map(site).collect();
            (reference.module, &reference.qualname, reference.line, sites)
        })
        .collect();
    let request = (sources, requested, optimize);
    let output = interpret(executable, SCRIPT, &request)?;
    let ((major, minor, free_threaded), compiled): Report = serde_json::from_slice(&output)
        .with_context(|| format!("cannot read what {} reports", executable.display()))?;
    if (major, minor, free_threaded)
        != (
            release.version.major,
            release.version.minor,
            release.free_threaded,
        )
    {
        bail!(
            "internal error: {} is not the interpreter of Python {release}",
            executable.display()
        );
    }
    let mut result = Compiled {
        codes: Vec::new(),
        sites: Vec::new(),
    };
    for (reference, compiled) in references.iter().zip(compiled) {
        let (code, places) = compiled.with_context(|| {
            format!(
                "internal error: {} defines no single `{}` on line {}",
                modules[reference.module].path, reference.qualname, reference.line
            )
        })?;
        result.codes.push(code);
        result.sites.push(array(&places));
    }
    Ok(result)
}

// What `script` prints when `executable` runs it with `request` as its input.
fn interpret(executable: &Path, script: &str, request: &impl Serialize) -> Result<Vec<u8>> {
    let mut child = Command::new(executable)
        .args(["-I", "-S", "-W", "ignore", "-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("cannot run {}", executable.display()))?;
    let mut stdin = child.stdin.take().context("the interpreter has no input")?;
    stdin
        .write_all(&serde_json::to_vec(request)?)
        .with_context(|| format!("cannot write to {}", executable.display()))?;
    drop(stdin);
    let output = child
        .wait_with_output()
        .with_context(|| format!("cannot run {}", executable.display()))?;
    if !output.status.success() {
        bail!(
            "{} cannot compile the program's native functions: {}",
            executable.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(output.stdout)
}

fn site(site: &Site) -> Value {
    let candidates: Vec<_> = site
        .candidates
        .iter()
        .map(|candidate| match candidate {
            Candidate::At { span, family, nth } => json!(["at", span_value(*span), family, nth]),
            Candidate::BackEdge { first, last } => json!(["back", first, last]),
        })
        .collect();
    let operand = site.operand.as_ref().map(|usage| match usage {
        Operand::Constant(ConstantUse::Value) => json!(["value"]),
        Operand::Constant(ConstantUse::List) => json!(["list"]),
        Operand::Constant(ConstantUse::Set) => json!(["set"]),
        Operand::Constant(ConstantUse::DictKeys(count)) => json!(["keys", count]),
        Operand::Free(name) => json!(["free", name]),
        Operand::Constant(ConstantUse::Text(text)) => json!(["text", text]),
    });
    json!([candidates, span_value(site.fallback), operand])
}

fn span_value(span: Span) -> Value {
    json!([span.line, span.column, span.end_line, span.end_column])
}

fn array(places: &[(i32, i32, Option<usize>)]) -> String {
    let mut array = String::from("[");
    for (lasti, line, index) in places {
        write!(
            array,
            "Site {{ lasti: {lasti}, line: {line}, index: {index:?} }}, "
        )
        .expect("a `String` takes any write");
    }
    array.push(']');
    array
}
