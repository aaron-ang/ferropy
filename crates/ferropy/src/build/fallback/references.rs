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

use std::{
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context as _, Result, bail};

use crate::{
    cpython::{Module, Reference},
    python_version::Release,
};

// Compiled at the default optimization level, which is the interpreter's
// unless the environment or a flag asks for another. Code compiled at
// another level differs and runs its source. Warnings go unreported: the
// program reports them when it runs.
const SCRIPT: &str = "\
import json, marshal, sys, sysconfig
sources, requested = json.loads(sys.stdin.buffer.read())
modules = [
    compile(source.encode(), path, 'exec', dont_inherit=True, optimize=0)
    for path, source in sources
]
references = []
for module, qualname, line in requested:
    found = [
        code for code in modules[module].co_consts
        if isinstance(code, type(modules[module]))
        and code.co_qualname == qualname and code.co_firstlineno == line
    ]
    references.append(list(marshal.dumps(found[0])) if len(found) == 1 else None)
release = [*sys.version_info[:2], sysconfig.get_config_var('Py_GIL_DISABLED') == 1]
print(json.dumps([release, references]))
";

// The interpreter's release and whether it is free-threaded, then the code
// of each reference, or `None` where its module defines no single code.
type Report = ((u8, u8, bool), Vec<Option<Vec<u8>>>);

/// The code of each of `references` to `modules`, as `marshal.dumps`
/// writes it with `executable`, the interpreter of `release`.
///
/// # Errors
///
/// Returns an error if the interpreter cannot run, is not `release`, or
/// cannot compile a module, or if a module defines no single code object
/// for a reference.
pub(super) fn compile(
    executable: &Path,
    release: Release,
    modules: &[Module],
    references: &[Reference],
) -> Result<Vec<Vec<u8>>> {
    let sources: Vec<_> = modules
        .iter()
        .map(|module| (module.path.as_str(), &module.source))
        .collect();
    let requested: Vec<_> = references
        .iter()
        .map(|reference| (reference.module, &reference.qualname, reference.line))
        .collect();
    let request = (sources, requested);
    let mut child = Command::new(executable)
        .args(["-I", "-S", "-W", "ignore", "-c", SCRIPT])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("cannot run {}", executable.display()))?;
    let mut stdin = child.stdin.take().context("the interpreter has no input")?;
    stdin
        .write_all(&serde_json::to_vec(&request)?)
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
    let ((major, minor, free_threaded), compiled): Report = serde_json::from_slice(&output.stdout)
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
    references
        .iter()
        .zip(compiled)
        .map(|(reference, code)| {
            code.with_context(|| {
                format!(
                    "internal error: {} defines no single `{}` on line {}",
                    modules[reference.module].path, reference.qualname, reference.line
                )
            })
        })
        .collect()
}
