mod support;

use std::fs;

use indoc::indoc;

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
    let pyproject = "[tool.ty.environment]\npython-version = \"3.14\"\n";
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
        ("ty.toml", "[environment]\npython-version = \"3.15\"\n"),
        (
            "pyproject.toml",
            "[tool.ty.environment]\npython-version = \"3.12\"\n",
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
            "[project]\nrequires-python = \">=3.11.2, <4\"\n",
        ),
    ];
    assert_eq!(target(&files, "src/app/main.py", &[]), Ok("V3_11".into()));
}

#[test]
fn project_virtual_environment() {
    let files = [
        ("main.py", PROGRAM),
        ("pyproject.toml", "[project]\nname = \"demo\"\n"),
        ("python/bin/.keep", ""),
        (
            ".venv/pyvenv.cfg",
            "home = {root}/python/bin\nversion_info = 3.13.1\n",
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
            "[tool.ty.environment]\npython-version = \"3.14\"\n",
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
        let pyproject = format!("[project]\nrequires-python = \"{requirement}\"\n");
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
        "[project]\nrequires-python = \">=3.9\"\n",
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
