use std::{fs, path::Path, process::Command};

use indoc::indoc;

use super::native;
use crate::support::{self, Program, per_release};

per_release!(
    imports_without_source,
    keeps_captured_functions,
    standard_operations,
    classes,
    descriptors,
    private_attributes,
    special_methods,
    module_namespace,
    split_definitions,
    package,
    rejects_other_names_for_packages,
);
per_release!(["3.12" python_3_12, "3.13" python_3_13, "3.14" python_3_14, "3.15" python_3_15]: overrides);
per_release!(free_threaded_only: rejects_free_threaded);

fn imports_without_source(python: &str) {
    let dir = support::test_dir();
    Program::fixture("python_extension", "fastmath.py").write(&dir);
    let marker = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
    let expected: Vec<_> = ["0", "1", "2"]
        .map(|optimize| {
            support::cpython(python)
                .current_dir(&dir)
                .env("PYTHONPATH", &marker)
                .env("PYTHONOPTIMIZE", optimize)
                .arg("caller.py")
                .output()
                .unwrap()
        })
        .into();
    for result in &expected {
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    support::lock(&dir, "fastmath.python");
    let executable =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    let output = extension_command(&dir, python, "fastmath.py", executable.trim())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    rejects_cargo_override(
        &dir,
        python,
        executable.trim(),
        &String::from_utf8(output.stdout).unwrap(),
    );
    fs::remove_file(dir.join("fastmath.py")).unwrap();
    if dir.join("__pycache__").exists() {
        fs::remove_dir_all(dir.join("__pycache__")).unwrap();
    }
    for (optimize, expected) in ["0", "1", "2"].into_iter().zip(expected) {
        let actual = support::cpython(python)
            .current_dir(&dir)
            .env_remove("PYTHONPATH")
            .env("PYTHONOPTIMIZE", optimize)
            .env("FERROPY_EXTENSION", "1")
            .arg("caller.py")
            .output()
            .unwrap();
        assert_eq!(
            support::Outcome::of(&actual),
            support::Outcome::of(&expected),
            "{python}, optimize={optimize}"
        );
    }
}

fn extension_command(dir: &Path, python: &str, module: &str, executable: &str) -> Command {
    let mut compiler = support::ferropy(dir);
    compiler.args(["build", "--python", "--python-version", python, module]);
    if !native::optimized() {
        compiler.arg("--debug");
    }
    compiler.env("PYO3_PYTHON", executable);
    compiler
}

fn standard_operations(python: &str) {
    imports_like_source(python, "python_extension_operations", "operations.py");
}

fn classes(python: &str) {
    imports_like_source(python, "python_extension_classes", "shapes.py");
}

fn package(python: &str) {
    imports_moved_like_source(python, "python_extension_package", "pkg/__init__.py", "pkg");
}

fn private_attributes(python: &str) {
    imports_like_source(python, "python_extension_private", "shapes.py");
}

fn special_methods(python: &str) {
    imports_like_source(python, "python_extension_special_methods", "shapes.py");
}

fn descriptors(python: &str) {
    imports_like_source(python, "python_extension_descriptors", "shapes.py");
}

// `typing.override` exists from 3.12, so this fixture runs there only.
fn overrides(python: &str) {
    imports_like_source(python, "python_extension_overrides", "shapes.py");
}

fn module_namespace(python: &str) {
    imports_like_source(python, "python_extension_namespace", "shapes.py");
}

fn split_definitions(python: &str) {
    imports_like_source(python, "python_extension_split", "shapes.py");
}

fn keeps_captured_functions(python: &str) {
    imports_like_source(python, "python_extension_aliases", "aliases.py");
}

// `caller.py` prints the same with the extension built from `module` as with
// its source, at each optimization level.
fn imports_like_source(python: &str, fixture: &str, module: &str) {
    let dir = support::test_dir();
    Program::fixture(fixture, module).write(&dir);
    let marker = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
    let expected: Vec<_> = ["0", "1", "2"]
        .map(|optimize| {
            support::cpython(python)
                .current_dir(&dir)
                .env("PYTHONPATH", &marker)
                .env("PYTHONOPTIMIZE", optimize)
                .arg("caller.py")
                .output()
                .unwrap()
        })
        .into();
    for output in &expected {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    support::lock(&dir, &module.replace(".py", ".python"));
    let executable =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    support::stdout(&mut extension_command(
        &dir,
        python,
        module,
        executable.trim(),
    ));
    fs::remove_file(dir.join(module)).unwrap();
    if dir.join("__pycache__").exists() {
        fs::remove_dir_all(dir.join("__pycache__")).unwrap();
    }
    for (optimize, expected) in ["0", "1", "2"].into_iter().zip(expected) {
        let actual = support::cpython(python)
            .current_dir(&dir)
            .env_remove("PYTHONPATH")
            .env("PYTHONOPTIMIZE", optimize)
            .env("FERROPY_EXTENSION", "1")
            .arg("caller.py")
            .output()
            .unwrap();
        assert_eq!(
            support::Outcome::of(&actual),
            support::Outcome::of(&expected),
            "{python}, optimize={optimize}"
        );
    }
}

// `caller.py` prints the same with the extension built from `entry` as with
// its source, at each optimization level. The extension and `caller.py` then
// run from an otherwise empty directory, so the sources are not importable.
fn imports_moved_like_source(python: &str, fixture: &str, entry: &str, name: &str) {
    let dir = support::test_dir();
    Program::fixture(fixture, entry).write(&dir);
    let marker = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
    let expected: Vec<_> = ["0", "1", "2"]
        .map(|optimize| {
            support::cpython(python)
                .current_dir(&dir)
                .env("PYTHONPATH", &marker)
                .env("PYTHONOPTIMIZE", optimize)
                .arg("caller.py")
                .output()
                .unwrap()
        })
        .into();
    for output in &expected {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    support::lock(&dir, &format!("{name}.python"));
    let executable =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    let out = dir.join("moved");
    fs::create_dir(&out).unwrap();
    support::stdout(
        extension_command(&dir, python, entry, executable.trim())
            .arg("-o")
            .arg(&out),
    );
    fs::copy(dir.join("caller.py"), out.join("caller.py")).unwrap();
    for (optimize, expected) in ["0", "1", "2"].into_iter().zip(expected) {
        let actual = support::cpython(python)
            .current_dir(&out)
            .env_remove("PYTHONPATH")
            .env("PYTHONOPTIMIZE", optimize)
            .env("FERROPY_EXTENSION", "1")
            .arg("caller.py")
            .output()
            .unwrap();
        assert_eq!(
            support::Outcome::of(&actual),
            support::Outcome::of(&expected),
            "{python}, optimize={optimize}"
        );
    }
}

fn rejects_cargo_override(dir: &Path, python: &str, executable: &str, artifact: &str) {
    let before = fs::read(dir.join(artifact.trim())).unwrap();
    let shim = dir.join(support::exe("python-probe"));
    support::stdout(
        Command::new("rustc")
            .env("FERROPY_TEST_INTERPRETER", executable)
            .arg(support::fixture("python_extension/probe.rs"))
            .arg("-o")
            .arg(&shim),
    );
    fs::create_dir(dir.join(".cargo")).unwrap();
    let config = toml::toml! {
        [env]
        PYO3_PYTHON = { value = (shim.to_str().unwrap()), force = true }
    };
    fs::write(
        dir.join(".cargo/config.toml"),
        toml::to_string(&config).unwrap(),
    )
    .unwrap();
    let mut compiler = support::ferropy(dir);
    compiler.arg("build");
    if !native::optimized() {
        compiler.arg("--debug");
    }
    let output = compiler
        .env("PYO3_PYTHON", executable)
        .args(["--python", "--python-version", python, "fastmath.py"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    // Cargo's diagnostics include temporary package paths.
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("Cargo changed the selected Python interpreter"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(dir.join(artifact.trim())).unwrap(), before);
    fs::remove_dir_all(dir.join(".cargo")).unwrap();
}

fn rejects_free_threaded(python: &str) {
    let error = support::rejection(
        "def value() -> int: return 1\n",
        &[
            "--python",
            "--python-version",
            python,
            "--output-format",
            "concise",
        ],
    );
    insta::allow_duplicates! {
        insta::assert_snapshot!(error, @"input.py:1:1: error[unsupported-syntax] a native extension for free-threaded Python is not supported");
    }
}

fn rejects_other_names_for_packages(python: &str) {
    let dir = support::test_dir();
    let executable =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    Program::from([("pkg/__init__.py", "X: int = 1\n")].as_slice()).write(&dir);
    for output in ["pkg.so", "other/__init__.so", "pkg/__init__.pyi"] {
        let result = extension_command(&dir, python, "pkg/__init__.py", executable.trim())
            .args(["-o", output])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert_eq!(
            String::from_utf8_lossy(&result.stderr),
            format!(
                "Error: CPython does not import a package from {output}; pass an existing directory that will hold pkg with -o\n"
            )
        );
        assert!(!dir.join(output).exists());
    }
}

#[test]
fn reports_unsupported_extensions() {
    let error = support::rejection(
        indoc! {"
        from ferropy import export
        @export
        def values(*args: int) -> int:
            return 1
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"input.py:3:5: error[unsupported-syntax] a function with `*args` or `**kwargs` is not supported");
    let error = support::rejection(
        indoc! {"
        from collections.abc import Callable
        from ferropy import export
        @export
        def scope(callback: Callable[[], object]) -> object:
            return callback()
        @export
        def ordered(items: list[int], key: Callable[[int], int]) -> list[int]:
            return sorted(items, key=key)
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"
    input.py:5:12: error[unsupported-syntax] a callable that may read the calling frame is not supported
    input.py:8:30: error[unsupported-syntax] a callable that may read the calling frame is not supported
    ");
}

#[test]
fn reports_unsupported_classes() {
    let error = support::rejection(
        indoc! {"
        from ferropy import export
        if True:
            class Blocked:
                pass
        class Outer:
            if True:
                def in_block(self) -> int:
                    return 1
            class Nested:
                def method(self) -> int:
                    return 2
            __new__ = None
            __class_getitem__: int = 3
            __init_subclass__ = None
        @export
        def helper() -> int:
            return 1
        class helper:
            pass
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"
    input.py:3:5: error[unsupported-syntax] a class defined in a module block is not supported
    input.py:7:9: error[unsupported-syntax] a function defined in a class block is not supported
    input.py:10:9: error[unsupported-syntax] a function in a nested class is not supported
    input.py:12:5: error[unsupported-syntax] assigning `__new__` in a class body is not supported
    input.py:13:5: error[unsupported-syntax] assigning `__class_getitem__` in a class body is not supported
    input.py:14:5: error[unsupported-syntax] assigning `__init_subclass__` in a class body is not supported
    input.py:18:1: error[unsupported-syntax] rebinding a compiled function during module initialization is not supported
    ");
}

#[test]
fn reports_nested_markers_and_captures() {
    let error = support::rejection(
        indoc! {"
        from ferropy import export
        class Outer:
            @export
            class Nested:
                pass
            try:
                pass
            except ValueError as __new__:
                pass
            match 1:
                case __init_subclass__:
                    pass
            match [1]:
                case [*__class_getitem__]:
                    pass
            match {}:
                case {**__new__}:
                    pass
        @export
        def helper() -> int:
            return 1
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"
    input.py:3:5: error[unsupported-syntax] export marker on a nested class is not supported
    input.py:8:26: error[unsupported-syntax] assigning `__new__` in a class body is not supported
    input.py:11:14: error[unsupported-syntax] assigning `__init_subclass__` in a class body is not supported
    input.py:14:16: error[unsupported-syntax] assigning `__class_getitem__` in a class body is not supported
    input.py:17:17: error[unsupported-syntax] assigning `__new__` in a class body is not supported
    ");
}

#[test]
fn reports_private_names_in_methods() {
    let error = support::rejection(
        indoc! {"
        class Locals:
            def value(self) -> int:
                __local = 1
                return __local
        class Parameter:
            def value(self, __param: int) -> int:
                return __param
        def take(*, __key: int) -> int:
            return __key
        class Keyword:
            def value(self) -> int:
                return take(__key=1)
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"
    input.py:3:9: error[unsupported-syntax] a private name in a method is not supported
    input.py:6:21: error[unsupported-syntax] a private name in a method is not supported
    input.py:12:21: error[unsupported-syntax] a private name in a method is not supported
    ");
}

#[test]
fn reports_unsupported_special_methods() {
    let error = support::rejection(
        indoc! {"
        from collections.abc import Callable, Iterator
        from typing import overload

        def same(f: Callable[..., int]) -> Callable[..., int]:
            return f
        class Box[T]:
            def __init__(self, value: T) -> None:
                self.value = value
        class Items:
            def __iter__(self) -> Iterator[int]:
                yield 1
            @same
            def decorated(self) -> int:
                return 1
            @overload
            def item(self, key: int) -> int: ...
            @overload
            def item(self, key: str) -> str: ...
            def item(self, key: int | str) -> int | str:
                return key
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"
    input.py:7:9: error[unsupported-syntax] a method of a class with type parameters is not supported
    input.py:11:9: error[unsupported-syntax] a generator or coroutine is not supported
    input.py:13:9: error[unsupported-syntax] a decorated function is not supported
    input.py:16:9: error[unsupported-syntax] a decorated function is not supported
    input.py:18:9: error[unsupported-syntax] a decorated function is not supported
    ");
}

#[test]
fn reports_unsupported_methods() {
    let error = support::rejection(
        indoc! {"
        class Unproven:
            def value(self, other):
                return other
        class Variadic:
            def value(self, *args: int) -> int:
                return 1
        class Generic[T]:
            def value(self) -> int:
                return 1
        class Unbinds:
            def value(self) -> int:
                del self
                return super().__hash__()
        class Captures:
            def value(self) -> object:
                s = super()
                return s
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"
    input.py:2:21: error[unsupported-type] a value without a proven type is not supported
    input.py:5:9: error[unsupported-syntax] a function with `*args` or `**kwargs` is not supported
    input.py:8:9: error[unsupported-syntax] a method of a class with type parameters is not supported
    input.py:12:13: error[unsupported-syntax] unbinding the first parameter of a method that calls `super()` is not supported
    input.py:16:13: error[unsupported-syntax] a function that reads the calling frame is not supported
    ");
}

#[test]
fn rejects_external_build_configuration() {
    let dir = support::test_dir();
    fs::write(dir.join("value.py"), "def value() -> int: return 1\n").unwrap();
    let output = support::ferropy(&dir)
        .env("PYO3_CONFIG_FILE", dir.join("other-python.txt"))
        .args(["build", "--python", "value.py"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("unset it and select the interpreter with PYO3_PYTHON")
    );
    assert!(!dir.join(".ferropy").exists());
}
