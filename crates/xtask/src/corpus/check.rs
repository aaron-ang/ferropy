//! Run `ferropy check` on a program and name the constructs that reject it.
//!
//! The concise format prints one `path:line:col: severity[code] message` line
//! per diagnostic. A construct is the message with the parts that vary
//! between programs, such as quoted source and type arguments, taken out, so
//! that the same blocker counts once however a program spells it.

use std::{
    mem,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};
use cargo_metadata::{Artifact, Message};
use serde::{Deserialize, Serialize};

/// What the strict gate decided about a program.
#[derive(Deserialize, Serialize)]
pub(super) enum Verdict {
    Accepted,
    /// The program's errors, in report order.
    Rejected(Vec<Rejection>),
    /// ferropy failed without a report, such as on an internal error.
    Failed(String),
}

/// One error that rejects a program.
#[derive(Deserialize, Serialize)]
pub(super) struct Rejection {
    pub(super) code: String,
    pub(super) construct: String,
}

/// Build the ferropy binary and return its path. The report runs it
/// thousands of times, and a release build compiles from scratch as fast as
/// a dev build, whose dependencies are optimized too.
pub(super) fn build_ferropy(workspace: &Path) -> Result<PathBuf> {
    eprintln!("Building ferropy");
    let output = Command::new(env!("CARGO"))
        .current_dir(workspace)
        .args([
            "build",
            "--locked",
            "--release",
            "--package=ferropy",
            "--bin=ferropy",
            "--message-format=json-render-diagnostics",
        ])
        .output()
        .context("cannot run cargo")?;
    if !output.status.success() {
        bail!(
            "cannot build ferropy: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    for message in Message::parse_stream(output.stdout.as_slice()) {
        if let Message::CompilerArtifact(Artifact {
            target,
            executable: Some(executable),
            ..
        }) = message?
            && target.name == "ferropy"
        {
            return Ok(executable.into_std_path_buf());
        }
    }
    bail!("cargo built no ferropy binary")
}

/// Check the program at `path` in `root` for the Python release `python`.
pub(super) fn check(ferropy: &Path, root: &Path, path: &str, python: &str) -> Result<Verdict> {
    let output = Command::new(ferropy)
        .current_dir(root)
        .args([
            "check",
            "--output-format=concise",
            "--python-version",
            python,
            path,
        ])
        .output()
        .with_context(|| format!("cannot run {}", ferropy.display()))?;
    if output.status.success() {
        return Ok(Verdict::Accepted);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let rejections: Vec<_> = stderr.lines().filter_map(parse).collect();
    Ok(
        if output.status.code() == Some(1) && !rejections.is_empty() {
            Verdict::Rejected(rejections)
        } else {
            Verdict::Failed(stderr.trim().to_owned())
        },
    )
}

/// Parse a concise diagnostic line, keeping only errors.
pub(super) fn parse(line: &str) -> Option<Rejection> {
    let (head, message) = line.split_once("] ")?;
    let (location, code) = head.rsplit_once('[')?;
    let severity = location.rsplit(' ').next()?;
    if !matches!(severity, "error" | "fatal") {
        return None;
    }
    Some(Rejection {
        code: code.to_owned(),
        construct: construct(code, message),
    })
}

/// Name the construct a message reports.
fn construct(code: &str, message: &str) -> String {
    // `<source>` has type <type>
    if let Some((_, ty)) = message.split_once("` has type ") {
        return format!("value of type `{}`", type_kind(ty));
    }
    // `<source>` has union type <type> where it needs one type
    if message.contains("` has union type ") {
        return "union where one type is needed".to_owned();
    }
    if matches!(code, "unsupported-syntax" | "unsupported-operation") {
        return generalize(message);
    }
    mask(message, |_| "…".to_owned())
}

/// Generalize an unsupported construct: modules and functions vary between
/// programs, and types keep only their kind.
fn generalize(construct: &str) -> String {
    for prefix in ["importing `", "calling `"] {
        if construct.starts_with(prefix) {
            let mut first = true;
            return mask(construct, |quoted| {
                if mem::take(&mut first) {
                    "…".to_owned()
                } else {
                    quoted.to_owned()
                }
            });
        }
    }
    mask(construct, |quoted| {
        if quoted.contains('[') {
            type_kind(quoted)
        } else {
            quoted.to_owned()
        }
    })
}

/// Replace each backquoted span of `text` with `replace` of its contents.
fn mask(text: &str, mut replace: impl FnMut(&str) -> String) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('`') {
        let Some((quoted, after)) = after.split_once('`') else {
            break;
        };
        result.push_str(before);
        result.push('`');
        result.push_str(&replace(quoted));
        result.push('`');
        rest = after;
    }
    result.push_str(rest);
    result
}

/// The kind of a type as ty displays it: its class without type arguments,
/// or the kind of value for functions, classes, modules and literals.
fn type_kind(ty: &str) -> String {
    let kind =
        if ty.starts_with("def ") || ty.starts_with("bound method ") || ty.starts_with("Overload[")
        {
            "function"
        } else if ty.starts_with('(') {
            // A callable such as `(int, /) -> str`, or a union of them.
            "callable"
        } else if ty.starts_with("<class ") || ty.starts_with("type[") {
            "class"
        } else if ty.starts_with("<module ") {
            "module"
        } else if ty.contains("Unknown") {
            "Unknown"
        } else if ty.contains(" | ") {
            "union"
        } else if let Some(literal) = ty.strip_prefix("Literal[") {
            if literal.starts_with(['"', '\'']) {
                "str"
            } else if literal.starts_with("b\"") || literal.starts_with("b'") {
                "bytes"
            } else if literal.starts_with("True") || literal.starts_with("False") {
                "bool"
            } else if literal.starts_with(|c: char| c == '-' || c.is_ascii_digit()) {
                "int"
            } else {
                // An enum member, such as `Color.RED`, has its class's kind.
                literal.split(['.', ',', ']']).next().unwrap_or(literal)
            }
        } else {
            let head = ty.split(['[', '(', ' ']).next().unwrap_or(ty);
            if head.contains('@') {
                "type variable"
            } else {
                head
            }
        };
    kind.to_owned()
}

#[cfg(test)]
mod tests;
