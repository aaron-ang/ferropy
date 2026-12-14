//! Fetch the corpus at the head of its repository's default branch.

use std::{fs, path::Path, process::Command};

use anyhow::{Context, Result, bail};

/// Check out the head of `repository`'s default branch in `dir`, reusing a
/// checkout there, and return the commit checked out.
///
/// # Errors
///
/// Returns an error if git fails.
pub(super) fn checkout(repository: &str, dir: &Path) -> Result<String> {
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    // Reinitializing an existing repository keeps its objects.
    git(dir, &["init", "--quiet"])?;
    eprintln!("Fetching {repository}");
    git(dir, &["fetch", "--quiet", "--depth=1", repository, "HEAD"])?;
    git(
        dir,
        &["checkout", "--quiet", "--force", "--detach", "FETCH_HEAD"],
    )?;
    git(dir, &["clean", "--quiet", "--force", "-dx"])?;
    Ok(git(dir, &["rev-parse", "HEAD"])?.trim().to_owned())
}

/// Run git on the repository in `dir`. Naming it explicitly keeps git from
/// falling back to an enclosing repository, such as the workspace's own.
fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg(format!("--git-dir={}", dir.join(".git").display()))
        .arg(format!("--work-tree={}", dir.display()))
        .args(args)
        .output()
        .context("cannot run git")?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8(output.stdout)?)
}
