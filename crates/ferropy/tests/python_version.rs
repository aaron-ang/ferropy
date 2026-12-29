#[path = "python_version/cpython.rs"]
mod cpython;
mod support;

use std::fs;

use indoc::{formatdoc, indoc};

use support::Program;

// A float operation makes the generated program declare its target release.
const PROGRAM: &str = "print(1.5 * 2)\n";

// Lay out `files` in a fresh directory and check `script` there, which
// writes its Rust without compiling it. `{root}` in a file stands for the
// directory. Activated environments are removed so only the files decide
// the release.
fn target(files: &[(&str, &str)], script: &str, args: &[&str]) -> Result<String, String> {
    // Outside the workspace, so no project file above it decides the release.
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let root = dir.display().to_string();
    let files: Vec<_> = files
        .iter()
        .map(|&(path, contents)| (path, contents.replace("{root}", &root)))
        .collect();
    let files: Vec<_> = files
        .iter()
        .map(|(path, contents)| (*path, contents.as_str()))
        .collect();
    Program::from(&files[..]).write(dir);
    let output = support::ferropy(dir)
        .env_remove("VIRTUAL_ENV")
        .env_remove("CONDA_PREFIX")
        .arg("check")
        .args(args)
        .arg(script)
        .output()
        .unwrap();
    if !output.status.success() {
        return Err(String::from_utf8(output.stderr).unwrap());
    }
    let rust = support::generated_rust(dir, script);
    let line = rust
        .lines()
        .find(|line| line.starts_with("const PYTHON"))
        .unwrap_or_else(|| panic!("{rust}"));
    Ok(line
        .rsplit("::")
        .next()
        .unwrap()
        .trim_end_matches(';')
        .to_owned())
}

#[test]
fn inline_script_metadata_comes_first() {
    let script = indoc! {r#"
        # /// script
        # requires-python = ">=3.13"
        # ///
        print(1.5 * 2)
    "#};
    let pyproject = indoc! {r#"
        [tool.ty.environment]
        python-version = "3.14"
    "#};
    assert_eq!(
        target(
            &[("main.py", script), ("pyproject.toml", pyproject)],
            "main.py",
            &[]
        ),
        Ok("V3_13".into())
    );
}

#[test]
fn ty_settings_precede_requires_python() {
    let pyproject = indoc! {r#"
        [project]
        requires-python = ">=3.12"

        [tool.ty.environment]
        python-version = "3.14"
    "#};
    assert_eq!(
        target(
            &[("main.py", PROGRAM), ("pyproject.toml", pyproject)],
            "main.py",
            &[]
        ),
        Ok("V3_14".into())
    );
}

#[test]
fn ty_toml_replaces_pyproject_settings() {
    let files = [
        ("main.py", PROGRAM),
        (
            "ty.toml",
            indoc! {r#"
                [environment]
                python-version = "3.15"
            "#},
        ),
        (
            "pyproject.toml",
            indoc! {r#"
                [tool.ty.environment]
                python-version = "3.12"
            "#},
        ),
    ];
    assert_eq!(target(&files, "main.py", &[]), Ok("V3_15".into()));
}

#[test]
fn requires_python_lower_bound_from_an_ancestor() {
    let files = [
        ("src/app/main.py", PROGRAM),
        (
            "pyproject.toml",
            indoc! {r#"
                [project]
                requires-python = ">=3.11.2, <4"
            "#},
        ),
    ];
    assert_eq!(target(&files, "src/app/main.py", &[]), Ok("V3_11".into()));
}

#[test]
fn project_virtual_environment() {
    let files = [
        ("main.py", PROGRAM),
        (
            "pyproject.toml",
            indoc! {r#"
                [project]
                name = "demo"
            "#},
        ),
        ("python/bin/.keep", ""),
        (
            ".venv/pyvenv.cfg",
            indoc! {"
                home = {root}/python/bin
                version_info = 3.13.1
            "},
        ),
    ];
    assert_eq!(target(&files, "main.py", &[]), Ok("V3_13".into()));
}

#[test]
fn flag_overrides_project_settings() {
    let files = [
        ("main.py", PROGRAM),
        (
            "pyproject.toml",
            indoc! {r#"
                [tool.ty.environment]
                python-version = "3.14"
            "#},
        ),
    ];
    assert_eq!(
        target(&files, "main.py", &["--python-version", "3.12"]),
        Ok("V3_12".into())
    );
}

#[test]
fn rejects_unsupported_or_unbounded_requirements() {
    for (requirement, reason) in [(">=3.9", "--python-version"), ("<3.14", "no lower bound")] {
        let pyproject = formatdoc! {r#"
            [project]
            requires-python = "{requirement}"
        "#};
        let error = target(
            &[("main.py", PROGRAM), ("pyproject.toml", &pyproject)],
            "main.py",
            &[],
        )
        .unwrap_err();
        assert!(
            error.contains("requires-python") && error.contains(reason),
            "{error}"
        );
    }
}

#[test]
fn type_inspection_accepts_any_release_ty_does() {
    let dir = support::tempdir();
    fs::write(dir.path().join("main.py"), PROGRAM).unwrap();
    fs::write(
        dir.path().join("pyproject.toml"),
        indoc! {r#"
            [project]
            requires-python = ">=3.9"
        "#},
    )
    .unwrap();
    let output = support::ferropy(dir.path())
        .args(["check", "--dump-types", "main.py"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// A free-threaded environment of a release whose free-threaded build ferropy
// cannot run stops a fallback build, since its packages' extensions would not
// load on the default build. Only the layout of a Unix environment shows the
// build.
#[cfg(unix)]
#[test]
fn rejects_a_free_threaded_environment_too_old_to_follow() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let root = dir.display();
    Program::from(
        &[
            (
                "main.py",
                "def untyped(x):\n    return x\n\nprint(untyped(1))\n",
            ),
            ("pyproject.toml", "[project]\nname = \"demo\"\n"),
            ("python/bin/.keep", ""),
            (".venv/lib/python3.13t/site-packages/.keep", ""),
            (
                ".venv/pyvenv.cfg",
                &format!("home = {root}/python/bin\nversion_info = 3.13.1\n"),
            ),
        ][..],
    )
    .write(dir);
    let output = support::ferropy(dir)
        .env_remove("VIRTUAL_ENV")
        .env_remove("CONDA_PREFIX")
        .args(["build", "main.py"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    // The environment's path is temporary.
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("ferropy supports free-threaded builds from Python 3.14, not 3.13, and")
            && stderr.contains(
                "uses its free-threaded build. Pass `--python-version 3.13` to run the default \
                 build"
            ),
        "{stderr}"
    );
}

#[test]
fn rejections_print_without_a_readable_environment() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    Program::from(
        &[
            (
                "pyproject.toml",
                "[project]\nname = \"x\"\nversion = \"0\"\nrequires-python = \">=3.12\"\n",
            ),
            ("main.py", "[1].__len__()\n"),
        ][..],
    )
    .write(dir);
    let output = support::ferropy(dir)
        .env("VIRTUAL_ENV", dir.join("missing"))
        .env_remove("CONDA_PREFIX")
        .args(["check", "--output-format", "concise", "main.py"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    insta::assert_snapshot!(String::from_utf8_lossy(&output.stderr), @"main.py:1:1: error[unsupported-operation] method `__len__` of `list[int]` is not supported");
}
