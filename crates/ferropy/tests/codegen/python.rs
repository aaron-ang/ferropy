#[cfg(unix)]
use std::os::unix;
use std::{
    fs,
    path::{MAIN_SEPARATOR, Path},
    process::{Command, Output},
};

use indoc::indoc;

use super::native;
use crate::support::{self, Program, per_release};

per_release!(
    imports_without_source,
    keeps_captured_functions,
    star_imports_the_marker,
    standard_operations,
    with_statements,
    classes,
    descriptors,
    private_attributes,
    special_methods,
    module_namespace,
    split_definitions,
    package,
    bundled_flat,
    bundled_subpackage,
    bundled_cycle,
    bundled_classes,
    bundled_raising,
    bundled_reload,
    bundled_namespace,
    bundled_import_order,
    bundled_resources,
    bundled_shared,
    bundled_same_name,
    bundled_retry,
    bundled_fallback,
    bundled_reimport,
    bundled_rebind,
    bundled_submodules,
    bundled_foreign_parents,
    builds_packages_in_place,
    builds_nested_packages,
    loads_packages_by_path,
    loads_packages_past_links,
    rejects_other_names_for_packages,
    bundled_unlisted_imports,
    listed_names,
    runs_under_project_paths,
);
per_release!(["3.12" python_3_12, "3.13" python_3_13, "3.14" python_3_14, "3.15" python_3_15]: overrides, generics, exception_groups);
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

fn with_statements(python: &str) {
    imports_like_source(python, "python_extension_with", "managers.py");
}

fn classes(python: &str) {
    imports_like_source(python, "python_extension_classes", "shapes.py");
}

fn package(python: &str) {
    imports_moved_like_source(python, "python_extension_package", "pkg/__init__.py", "pkg");
}

// Modules that the entry imports sit beside it in one file. The caller runs
// with the extension alone in its directory.
fn bundled_flat(python: &str) {
    imports_moved_like_source(python, "python_extension_flat", "app.py", "app");
}

fn bundled_subpackage(python: &str) {
    imports_moved_like_source(
        python,
        "python_extension_subpackage",
        "pkg/__init__.py",
        "pkg",
    );
}

fn bundled_cycle(python: &str) {
    imports_moved_like_source(python, "python_extension_cycle", "app.py", "app");
}

fn bundled_classes(python: &str) {
    imports_moved_like_source(python, "python_extension_bundled_classes", "app.py", "app");
}

fn bundled_raising(python: &str) {
    imports_moved_like_source(python, "python_extension_raising", "app.py", "app");
}

fn bundled_reload(python: &str) {
    imports_moved_like_source(python, "python_extension_reload", "app.py", "app");
}

fn bundled_namespace(python: &str) {
    imports_moved_like_source(python, "python_extension_namespace_bundle", "app.py", "app");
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

// 3.12 introduced type parameters.
fn generics(python: &str) {
    imports_like_source(python, "python_extension_generics", "boxes.py");
}

// 3.11 exports nothing that builds what `except*` clauses raise.
fn exception_groups(python: &str) {
    imports_like_source(python, "python_extension_groups", "groups.py");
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

fn star_imports_the_marker(python: &str) {
    imports_like_source(python, "python_extension_star_marker", "marked.py");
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
    moved_like_source(python, fixture, entry, name, &[]);
}

// Like `imports_moved_like_source`, and copies the `data` files of the fixture
// beside the sources and beside the extension.
fn moved_like_source(python: &str, fixture: &str, entry: &str, name: &str, data: &[&str]) {
    let dir = support::test_dir();
    Program::fixture(fixture, entry).write(&dir);
    let copy = |to: &Path| {
        for file in data {
            let target = to.join(file);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::copy(support::fixture(&format!("{fixture}/{file}")), target).unwrap();
        }
    };
    copy(&dir);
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
    copy(&out);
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

// Tracebacks, warnings, `co_filename` and `inspect` show what they show with
// the source, except that each module's path is relative to the project.
fn runs_under_project_paths(python: &str) {
    const MODULE: &str = indoc! {r#"
        import warnings

        warnings.warn("loading")

        class Half:
            def of(self, n: int) -> int:
                return n // (n - n)

        def half(n: int) -> int:
            return Half().of(n)
    "#};
    const CALLER: &str = indoc! {r#"
        import importlib
        import inspect
        import sys
        import traceback
        import warnings

        entry, *names = sys.argv[1:]
        with warnings.catch_warnings(record=True) as caught:
            warnings.simplefilter("always")
            importlib.import_module(entry)
        for warning in caught:
            print(warnings.formatwarning(warning.message, warning.category, warning.filename, warning.lineno))
        for name in [entry, *names]:
            module = sys.modules[name]
            for function in (module.half, module.Half.of):
                function = inspect.unwrap(function)
                print(function.__code__.co_filename, inspect.getsourcefile(function))
                print(inspect.getsource(function))
            if name != entry:  # A class is looked up by `__file__`, the extension.
                print(inspect.getsource(module.Half))
            try:
                module.half(3)
            except ZeroDivisionError as error:
                print("".join(traceback.format_tb(error.__traceback__.tb_next)))
    "#};
    for (entry, name, others) in [
        ("app.py", "app", &["helpers"][..]),
        ("pkg/__init__.py", "pkg", &["pkg.core", "helpers"]),
    ] {
        let dir = support::test_dir();
        let source = dir.join("source");
        let out = dir.join("out");
        fs::create_dir(&out).unwrap();
        let imports = format!("import {}\n", others.join(", "));
        let program = [
            (entry.to_owned(), imports + MODULE),
            ("helpers.py".to_owned(), MODULE.to_owned()),
            ("pkg/core.py".to_owned(), MODULE.to_owned()),
        ];
        for (path, text) in program {
            let path = source.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        support::lock(&source, &format!("{name}.python"));
        let executable = support::stdout(
            support::cpython(python).args(["-c", "import sys; print(sys.executable)"]),
        );
        support::stdout(
            extension_command(&source, python, entry, executable.trim())
                .arg("-o")
                .arg(&out),
        );
        let [expected, actual] = [&source, &out].map(|dir| {
            fs::write(dir.join("caller.py"), CALLER).unwrap();
            support::stdout(
                support::cpython(python)
                    .current_dir(dir)
                    .arg("caller.py")
                    .arg(name)
                    .args(others),
            )
        });
        let prefix = format!("{}{}", source.display(), MAIN_SEPARATOR);
        let expected = expected.replace(&prefix, "").replace(MAIN_SEPARATOR, "/");
        assert!(actual.contains("helpers.py helpers.py"), "{actual}");
        assert_eq!(actual, expected, "{python}, {entry}");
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

#[test]
fn reports_unsupported_extensions() {
    let error = support::rejection(
        indoc! {"
        def values(*args: int) -> int:
            return 1
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"input.py:1:5: error[unsupported-syntax] a function with `*args` or `**kwargs` is not supported");
    let error = support::rejection(
        indoc! {"
        from collections.abc import Callable
        def scope(callback: Callable[[], object]) -> object:
            return callback()
        def ordered(items: list[int], key: Callable[[int], int]) -> list[int]:
            return sorted(items, key=key)
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"
    input.py:3:12: error[unsupported-syntax] a callable that may read the calling frame is not supported
    input.py:5:30: error[unsupported-syntax] a callable that may read the calling frame is not supported
    ");
}

#[test]
fn reports_computed_dunder_all() {
    let error = support::rejection(
        indoc! {"
        def first() -> int:
            return 1
        __all__ = ['first']
        __all__ += ['first']
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"input.py:3:1: error[unsupported-syntax] an `__all__` other than one literal list or tuple of strings that the module uses nowhere else is not supported");
}

#[test]
fn reports_unsupported_classes() {
    let error = support::rejection(
        indoc! {"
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
        def helper() -> int:
            return 1
        class helper:
            pass
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"
    input.py:2:5: error[unsupported-syntax] a class defined in a module block is not supported
    input.py:6:9: error[unsupported-syntax] a function defined in a class block is not supported
    input.py:9:9: error[unsupported-syntax] a function in a nested class is not supported
    input.py:11:5: error[unsupported-syntax] assigning `__new__` in a class body is not supported
    input.py:12:5: error[unsupported-syntax] assigning `__class_getitem__` in a class body is not supported
    input.py:13:5: error[unsupported-syntax] assigning `__init_subclass__` in a class body is not supported
    input.py:16:1: error[unsupported-syntax] rebinding a compiled function during module initialization is not supported
    ");
}

#[test]
fn reports_nested_markers_and_captures() {
    let error = support::rejection(
        indoc! {"
        from ferropy import native
        class Outer:
            @native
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
        @native
        def helper() -> int:
            return 1
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"
    input.py:3:5: error[native-marker] native marker on a class is not supported
    input.py:8:26: error[unsupported-syntax] assigning `__new__` in a class body is not supported
    input.py:11:14: error[unsupported-syntax] assigning `__init_subclass__` in a class body is not supported
    input.py:14:16: error[unsupported-syntax] assigning `__class_getitem__` in a class body is not supported
    input.py:17:17: error[unsupported-syntax] assigning `__new__` in a class body is not supported
    ");
    let error = support::rejection(
        [
            ("app.py", "import helpers\nfrom ferropy import native\n@native\ndef run() -> int:\n    return helpers.f()\n"),
            ("helpers.py", "from ferropy import native\nclass Outer:\n    @native\n    class Nested:\n        pass\ndef f() -> int:\n    return 1\n"),
        ]
        .as_slice(),
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"helpers.py:3:5: error[native-marker] native marker on a class is not supported");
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
    input.py:8:9: error[unsupported-syntax] a generator or coroutine is not supported
    input.py:10:9: error[unsupported-syntax] a decorated function is not supported
    input.py:13:9: error[unsupported-syntax] a decorated function is not supported
    input.py:15:9: error[unsupported-syntax] a decorated function is not supported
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
    input.py:9:13: error[unsupported-syntax] unbinding the first parameter of a method that calls `super()` is not supported
    input.py:13:13: error[unsupported-syntax] a function that reads the calling frame is not supported
    ");
}

#[test]
fn reports_except_star_before_its_c_api() {
    let error = support::rejection(
        indoc! {"
        def handles() -> None:
            try:
                print(1)
            except* ValueError:
                print(2)
    "},
        &[
            "--python",
            "--python-version",
            "3.11",
            "--output-format",
            "concise",
        ],
    );
    insta::assert_snapshot!(error, @"input.py:2:5: error[unsupported-syntax] an `except*` clause is not supported");
}

#[test]
fn reports_jumps_out_of_except_star() {
    let error = support::rejection(
        indoc! {"
        def returns() -> int:
            try:
                return 1
            except* ValueError:
                return 2
        def breaks() -> None:
            for i in range(3):
                try:
                    print(i)
                except* ValueError:
                    for j in range(3):
                        break
                    break
    "},
        &[
            "--python",
            "--python-version",
            "3.14",
            "--output-format",
            "concise",
        ],
    );
    insta::assert_snapshot!(error, @"
    input.py:5:9: error[unsupported-syntax] `return` in an `except*` clause is not supported
    input.py:13:13: error[unsupported-syntax] `break` in an `except*` clause is not supported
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

#[test]
fn reports_bundled_modules() {
    let args = ["--python", "--output-format", "concise"];
    let error = support::rejection(
        [("app.py", "import app\ndef run() -> int:\n    return 1\n")].as_slice(),
        &args,
    );
    insta::assert_snapshot!(error, @"app.py:1:1: error[unsupported-syntax] importing the entry module is not supported");
    let error = support::rejection(
        [
            (
                "app.py",
                "import helpers\ndef run() -> int:\n    return helpers.f()\n",
            ),
            ("helpers.py", "def f() -> int:\n    return 1\n"),
            ("helpers.pyi", "def f() -> int: ...\n"),
        ]
        .as_slice(),
        &args,
    );
    insta::assert_snapshot!(error, @"app.py:1:1: error[unsupported-syntax] importing `helpers` from a stub file is not supported");
    let error = support::rejection(
        [
            (
                "app.py",
                "import helpers\ndef run() -> int:\n    return helpers.f(1)\n",
            ),
            ("helpers.py", "def f(x):\n    return x\n"),
        ]
        .as_slice(),
        &args,
    );
    insta::assert_snapshot!(error, @"helpers.py:1:7: error[unsupported-type] a value without a proven type is not supported");
    let error = support::rejection(
        [
            ("app.py", "import broken\ndef run() -> int:\n    return 1\n"),
            ("broken.py", "def (:\n"),
        ]
        .as_slice(),
        &args,
    );
    insta::assert_snapshot!(error, @"
    app.py:1:1: error[unsupported-syntax] importing `broken`, which does not parse, is not supported
    broken.py:1:5: error[invalid-syntax] Expected an identifier
    broken.py:1:6: error[invalid-syntax] Expected a parameter or the end of the parameter list
    broken.py:2:1: error[invalid-syntax] unexpected EOF while parsing
");
    let error = support::rejection(
        [
            (
                "pkg/__init__.py",
                "import pkg.b\nX: int = 1\ndef run() -> int:\n    return pkg.X\n",
            ),
            ("pkg/b.py", "V: int = 1\n"),
        ]
        .as_slice(),
        &args,
    );
    insta::assert_snapshot!(error, @"pkg/__init__.py:4:12: error[unsupported-syntax] using the entry module's attribute `X` is not supported");
    let error = support::rejection(
        [
            (
                "app.py",
                "from . import helpers\ndef run() -> int:\n    return helpers.f()\n",
            ),
            ("helpers.py", "def f() -> int:\n    return 1\n"),
        ]
        .as_slice(),
        &args,
    );
    insta::assert_snapshot!(error, @"
    app.py:1:1: error[import-not-found] Cannot resolve imported module `.`
    app.py:3:12: error[unsupported-type] a value without a proven type is not supported
    ");
    let error = support::rejection(
        [
            (
                "app.py",
                "def run() -> int:\n    import helpers\n    return helpers.f()\n",
            ),
            ("helpers.py", "def f() -> int:\n    return 1\n"),
        ]
        .as_slice(),
        &args,
    );
    insta::assert_snapshot!(error, @"app.py:2:5: error[unsupported-syntax] an import in a function is not supported");
}

// A bundled module is found only when nothing else serves its name first, so
// a caller that imports it before the entry sees what the entry would see
// beside the extension: nothing, unless its source is on disk.
fn bundled_resources(python: &str) {
    moved_like_source(
        python,
        "python_extension_resources",
        "pkg/__init__.py",
        "pkg",
        &["pkg/data.txt", "pkg/sub/data.txt"],
    );
}

// Two extensions in one process bundle different submodules of a namespace
// package and of a regular package that they share.
fn bundled_shared(python: &str) {
    let dir = support::test_dir();
    Program::fixture("python_extension_shared", "appa.py").write(&dir);
    let expected = source_runs(python, &dir);
    let out = dir.join("moved");
    fs::create_dir(&out).unwrap();
    build_into(
        &dir,
        python,
        &out,
        &[
            ("appa.py", "appa"),
            ("appb.py", "appb"),
            ("appc.py", "appc"),
            ("appd.py", "appd"),
        ],
    );
    fs::copy(dir.join("caller.py"), out.join("caller.py")).unwrap();
    assert_extension_runs(python, &out, &expected);
}

// Two extensions bundle a module of the same name from different sources. The
// one imported first supplies it to both.
fn bundled_same_name(python: &str) {
    let root = support::test_dir();
    let first = root.join("first");
    Program::from(
        [
            (
                "appa.py",
                "import helpers\ndef run() -> str:\n    return helpers.NAME\n",
            ),
            ("helpers.py", "NAME: str = 'a'\n"),
        ]
        .as_slice(),
    )
    .write(&first);
    let second = root.join("second");
    Program::from(
        [
            (
                "appb.py",
                "import helpers\ndef run() -> str:\n    return helpers.NAME\n",
            ),
            ("helpers.py", "NAME: str = 'b'\n"),
        ]
        .as_slice(),
    )
    .write(&second);
    let out = root.join("out");
    fs::create_dir(&out).unwrap();
    build_into(&first, python, &out, &[("appa.py", "appa")]);
    build_into(&second, python, &out, &[("appb.py", "appb")]);
    fs::write(
        out.join("caller.py"),
        "import appa\nimport appb\nprint(appa.run(), appb.run())\n",
    )
    .unwrap();
    for optimize in ["0", "1", "2"] {
        let actual = support::cpython(python)
            .current_dir(&out)
            .env_remove("PYTHONPATH")
            .env("PYTHONOPTIMIZE", optimize)
            .env("FERROPY_EXTENSION", "1")
            .arg("caller.py")
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout).trim_end(),
            "a a",
            "{python}, optimize={optimize}"
        );
    }
}

// The entry fails with an uncaught exception, then succeeds once a condition
// changes, and imports a further namespace submodule.
fn bundled_retry(python: &str) {
    imports_moved_like_source(python, "python_extension_retry", "app.py", "app");
}

// The caller gives up on an entry that failed, and imports another module of
// the same name as a bundled one from elsewhere.
fn bundled_fallback(python: &str) {
    let dir = support::test_dir();
    Program::from(
        [
            ("app.py", "import helpers\nimport lib.h\nif len(helpers.NAME + lib.h.NAME) > 0:\n    raise ImportError('failed')\n"),
            ("helpers.py", "NAME: str = 'bundled'\n"),
            ("lib/h.py", "NAME: str = 'bundled'\n"),
            ("slow/helpers.py", "NAME = 'fallback'\n"),
            ("slow/lib/h.py", "NAME = 'fallback'\n"),
            ("caller.py", "import sys\ntry:\n    import app\nexcept ImportError as error:\n    print(error)\nroot = sys.path.pop(0)\nsys.path.append(root + '/slow')\nfor name in ['helpers', 'lib.h', 'lib']:\n    del sys.modules[name]\nimport helpers\nimport lib.h\nprint(helpers.NAME, lib.h.NAME)\n"),
        ]
        .as_slice(),
    )
    .write(&dir);
    let expected = source_runs(python, &dir);
    let out = dir.join("moved");
    fs::create_dir_all(out.join("slow/lib")).unwrap();
    build_into(&dir, python, &out, &[("app.py", "app")]);
    for file in ["caller.py", "slow/helpers.py", "slow/lib/h.py"] {
        fs::copy(dir.join(file), out.join(file)).unwrap();
    }
    assert_extension_runs(python, &out, &expected);
}

// A package entry is imported again after `del sys.modules`, then imports a
// submodule that was not loaded before.
fn bundled_reimport(python: &str) {
    imports_moved_like_source(
        python,
        "python_extension_reimport",
        "pkg/__init__.py",
        "pkg",
    );
}

// A submodule that the entry binds by name is reloaded, and the entry keeps
// its function of that name.
fn bundled_rebind(python: &str) {
    imports_moved_like_source(python, "python_extension_rebind", "pkg/__init__.py", "pkg");
}

// A submodule that replaces itself in `sys.modules`, a namespace subpackage
// of the entry, a submodule first imported after initialization, and one on
// disk that the entry imports by a computed name.
fn bundled_submodules(python: &str) {
    moved_like_source(
        python,
        "python_extension_submodules",
        "pkg/__init__.py",
        "pkg",
        &["pkg/extra.py"],
    );
}

// One extension bundles a submodule of a package that is another extension's
// entry, and one of a namespace package that Python loaded from elsewhere.
fn bundled_foreign_parents(python: &str) {
    let dir = support::test_dir();
    Program::from(
        [
            ("app.py", "from lib.b import B\nfrom pkg.other import OTHER\ndef run() -> str:\n    return B + OTHER\n"),
            ("pkg/__init__.py", "from .core import CORE\ndef run() -> str:\n    return CORE\n"),
            ("pkg/core.py", "CORE: str = 'core'\n"),
            ("pkg/other.py", "OTHER: str = 'other'\n"),
            ("lib/b.py", "B: str = 'b'\n"),
            ("elsewhere/lib/x.py", "X: str = 'x'\n"),
            ("caller.py", "import os\nimport sys\nsys.path.append(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'elsewhere'))\nimport lib.x\nimport pkg\nimport app\nprint(lib.x.X, pkg.run(), app.run())\nimport importlib\nloader = type(pkg.__spec__.loader)\nprint(type(importlib.reload(pkg).__spec__.loader) is loader, pkg.run())\n"),
        ]
        .as_slice(),
    )
    .write(&dir);
    let expected = source_runs(python, &dir);
    let out = dir.join("moved");
    fs::create_dir_all(out.join("elsewhere/lib")).unwrap();
    build_into(
        &dir,
        python,
        &out,
        &[("app.py", "app"), ("pkg/__init__.py", "pkg")],
    );
    for file in ["caller.py", "elsewhere/lib/x.py"] {
        fs::copy(dir.join(file), out.join(file)).unwrap();
    }
    assert_extension_runs(python, &out, &expected);
}

// Imports a submodule between the moment CPython publishes the entry and the
// moment it initializes it, as another thread can before 3.13. Later releases
// make that import wait for the entry.
const EARLY_IMPORT: &str = r#"
import importlib
import sys
from importlib.machinery import ExtensionFileLoader

run = ExtensionFileLoader.exec_module


def exec_module(self, module):
    if module.__name__ == "pkg" and sys.version_info < (3, 13):
        importlib.import_module("pkg.core")
    run(self, module)


ExtensionFileLoader.exec_module = exec_module
import pkg

pkg.run(1)
core = sys.modules["pkg.core"]
print(core.__name__, core.__spec__.loader_state)
"#;

// By default a package builds to `pkg/__init__<suffix>` in the current
// directory, here the source package. CPython prefers it to `__init__.py`, and
// the bundled modules win over their sources, which raise if they run. The
// rest of the directory still comes from disk.
fn builds_packages_in_place(python: &str) {
    let dir = support::test_dir();
    let fixture = "python_extension_in_place";
    Program::fixture(fixture, "pkg/__init__.py").write(&dir);
    let unbundled = ["pkg/__main__.py", "pkg/plugin.py", "pkg/data.txt"];
    for file in unbundled {
        fs::copy(
            support::fixture(&format!("{fixture}/{file}")),
            dir.join(file),
        )
        .unwrap();
    }
    let expected = source_runs(python, &dir);
    support::lock(&dir, "pkg.python");
    let executable =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    support::stdout(&mut extension_command(
        &dir,
        python,
        "pkg/__init__.py",
        executable.trim(),
    ));
    for file in unbundled {
        assert!(dir.join(file).exists(), "{file}");
    }
    for source in [
        "helpers.py",
        "pkg/__init__.py",
        "pkg/core.py",
        "pkg/sub/__init__.py",
        "pkg/sub/mod.py",
        "pkg/ns/deep.py",
    ] {
        fs::write(dir.join(source), "raise RuntimeError(__file__)\n").unwrap();
    }
    assert_extension_runs(python, &dir, &expected);
    fs::write(dir.join("caller.py"), EARLY_IMPORT).unwrap();
    let output = support::stdout(support::cpython(python).current_dir(&dir).arg("caller.py"));
    assert_eq!(output.trim_end(), "pkg.core ferropy bundle", "{python}");
}

// The package's directory has another name than the package, which a caller
// loads by its path, and the entry extends its own `__path__`.
fn loads_packages_by_path(python: &str) {
    let dir = support::test_dir();
    Program::from(
        [
            ("pkg/__init__.py", "__path__ = [*__path__, 'extra']\nfrom .core import value\n"),
            ("pkg/core.py", "def value() -> int:\n    return 7\n"),
            ("caller.py", "import sys\nfrom importlib.util import module_from_spec, spec_from_file_location\nfrom pathlib import Path\nhome = Path(__file__).resolve().parent / 'pkg-1.2'\nspec = spec_from_file_location('pkg', next(home.glob('__init__.*')), submodule_search_locations=[str(home)])\npkg = module_from_spec(spec)\nsys.modules['pkg'] = pkg\nspec.loader.exec_module(pkg)\nprint(pkg.value(), Path(sys.modules['pkg.core'].__file__).parent.name, pkg.__path__[1:])\n"),
        ]
        .as_slice(),
    )
    .write(&dir);
    let out = dir.join("moved");
    fs::create_dir(&out).unwrap();
    build_into(&dir, python, &out, &[("pkg/__init__.py", "pkg")]);
    fs::copy(dir.join("caller.py"), out.join("caller.py")).unwrap();
    for package in [dir.join("pkg"), out.join("pkg")] {
        fs::rename(&package, package.with_file_name("pkg-1.2")).unwrap();
    }
    let expected = source_runs(python, &dir);
    assert_extension_runs(python, &out, &expected);
}

// `..` on `sys.path` leaves the target of the link before it, not the directory
// that holds the link.
fn loads_packages_past_links(python: &str) {
    let dir = support::test_dir();
    Program::from(
        [
            ("root/pkg/__init__.py", "import helpers\nfrom .core import value\n\ndef total() -> int:\n    return value() + helpers.ONE\n"),
            ("root/pkg/core.py", "def value() -> int:\n    return 7\n"),
            ("root/helpers.py", "ONE: int = 1\n"),
            ("root/deep/empty.txt", ""),
            ("caller.py", "import os\nimport sys\nhome = 'root'\nif os.name == 'posix':\n    os.makedirs('far', exist_ok=True)\n    if not os.path.lexists('far/up'):\n        os.symlink('../root/deep', 'far/up')\n    home = 'far/up/..'\nsys.path.insert(0, os.path.abspath('.') + '/' + home)\nimport pkg\nprint(pkg.total())\nfor name in ('helpers', 'pkg.core'):\n    print(os.path.relpath(os.path.realpath(sys.modules[name].__file__)))\n"),
        ]
        .as_slice(),
    )
    .write(&dir);
    let expected = source_runs(python, &dir);
    let root = dir.join("root");
    build_into(&root, python, &root, &[("pkg/__init__.py", "pkg")]);
    for source in ["helpers.py", "pkg/core.py"] {
        fs::write(root.join(source), "raise RuntimeError(__file__)\n").unwrap();
    }
    assert_extension_runs(python, &dir, &expected);
}

// The extension of a package that lies in another package.
fn builds_nested_packages(python: &str) {
    let dir = support::test_dir();
    Program::from(
        [
            ("outer/pkg/__init__.py", "from .core import value\n"),
            ("outer/pkg/core.py", "def value() -> int:\n    return 7\n"),
            ("outer/__init__.py", "NAME = 'outer'\n"),
            ("caller.py", "import importlib\nimport outer.pkg\nfrom outer.pkg import core\nprint(outer.pkg.value(), core.__name__, core.__package__, outer.pkg.__package__)\nprint(importlib.reload(outer.pkg).__package__, outer.pkg.core is core)\n"),
        ]
        .as_slice(),
    )
    .write(&dir);
    let expected = source_runs(python, &dir);
    let outer = dir.join("outer");
    build_into(&outer, python, &outer, &[("pkg/__init__.py", "pkg")]);
    assert_extension_runs(python, &dir, &expected);
}

#[cfg(unix)]
#[test]
fn rejects_packages_linked_under_another_name() {
    let dir = support::test_dir();
    Program::from(
        [
            ("pkg/__init__.py", "from .core import X\n"),
            ("pkg/core.py", "X: int = 1\n"),
        ]
        .as_slice(),
    )
    .write(&dir);
    unix::fs::symlink("pkg", dir.join("alias")).unwrap();
    let output = support::ferropy(&dir)
        .args(["build", "--python", "alias/__init__.py"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("the package alias resolves to ")
            && error.contains("whose modules belong to pkg; build that file instead"),
        "{error}"
    );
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

// An entry whose `__all__` leaves out a function that it imports from a
// bundled module does not export it, so `pkg.size` is absent, where the
// source binds the function.
fn bundled_unlisted_imports(python: &str) {
    let dir = support::test_dir();
    Program::fixture("python_extension_unlisted_imports", "pkg/__init__.py").write(&dir);
    let out = dir.join("moved");
    fs::create_dir(&out).unwrap();
    build_into(&dir, python, &out, &[("pkg/__init__.py", "pkg")]);
    fs::copy(dir.join("caller.py"), out.join("caller.py")).unwrap();
    for optimize in ["0", "1", "2"] {
        let actual = support::cpython(python)
            .current_dir(&out)
            .env_remove("PYTHONPATH")
            .env("PYTHONOPTIMIZE", optimize)
            .env("FERROPY_EXTENSION", "1")
            .arg("caller.py")
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout).trim_end(),
            "3 False",
            "{python}, optimize={optimize}"
        );
    }
}

// The names in a literal `__all__` are the public ones, whatever their
// underscores.
fn listed_names(python: &str) {
    let dir = support::test_dir();
    Program::fixture("python_extension_listed", "listed.py").write(&dir);
    let out = dir.join("moved");
    fs::create_dir(&out).unwrap();
    build_into(&dir, python, &out, &[("listed.py", "listed")]);
    fs::copy(dir.join("caller.py"), out.join("caller.py")).unwrap();
    let actual = support::cpython(python)
        .current_dir(&out)
        .env_remove("PYTHONPATH")
        .env("FERROPY_EXTENSION", "1")
        .arg("caller.py")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout).trim_end(),
        support::text_mode("3 2 3\nFalse False"),
        "{python}: {}",
        String::from_utf8_lossy(&actual.stderr)
    );
}

// The extensions built from `entries`, each a `(file, name)` pair, beside one
// another in `out`.
fn build_into(dir: &Path, python: &str, out: &Path, entries: &[(&str, &str)]) {
    let executable =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    for (entry, name) in entries {
        support::lock(dir, &format!("{name}.python"));
        support::stdout(
            extension_command(dir, python, entry, executable.trim())
                .arg("-o")
                .arg(out),
        );
    }
}

// `caller.py` run from the sources in `dir` at each optimization level.
fn source_runs(python: &str, dir: &Path) -> Vec<Output> {
    let marker = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
    ["0", "1", "2"]
        .map(|optimize| {
            let output = support::cpython(python)
                .current_dir(dir)
                .env("PYTHONPATH", &marker)
                .env("PYTHONOPTIMIZE", optimize)
                .arg("caller.py")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            output
        })
        .into()
}

// `caller.py` run in `dir` with the extensions beside it, at each optimization
// level, must give the outcomes of `expected`.
fn assert_extension_runs(python: &str, dir: &Path, expected: &[Output]) {
    for (optimize, expected) in ["0", "1", "2"].into_iter().zip(expected) {
        let actual = support::cpython(python)
            .current_dir(dir)
            .env_remove("PYTHONPATH")
            .env("PYTHONOPTIMIZE", optimize)
            .env("FERROPY_EXTENSION", "1")
            .arg("caller.py")
            .output()
            .unwrap();
        assert_eq!(
            support::Outcome::of(&actual),
            support::Outcome::of(expected),
            "{python}, optimize={optimize}"
        );
    }
}

fn bundled_import_order(python: &str) {
    let dir = support::test_dir();
    Program::from(
        [
            (
                "app.py",
                "import helpers\ndef run() -> int:\n    return helpers.f()\n",
            ),
            (
                "helpers.py",
                "MARK: str = 'bundled'\ndef f() -> int:\n    return 1\n",
            ),
        ]
        .as_slice(),
    )
    .write(&dir);
    support::lock(&dir, "app.python");
    let executable =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    let out = dir.join("moved");
    fs::create_dir(&out).unwrap();
    support::stdout(
        extension_command(&dir, python, "app.py", executable.trim())
            .arg("-o")
            .arg(&out),
    );
    let run = |caller: &str| {
        fs::write(out.join(format!("{caller}.py")), caller_source(caller)).unwrap();
        let output = support::cpython(python)
            .current_dir(&out)
            .env_remove("PYTHONPATH")
            .env("FERROPY_EXTENSION", "1")
            .arg(format!("{caller}.py"))
            .output()
            .unwrap();
        // Python ends lines with `\r\n` on Windows.
        (String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr))
            .replace("\r\n", "\n")
    };
    let missing = run("missing");
    fs::write(
        out.join("helpers.py"),
        "MARK: str = 'disk'\ndef f() -> int:\n    return 2\n",
    )
    .unwrap();
    let disk = run("disk");
    fs::remove_file(out.join("helpers.py")).unwrap();
    fs::create_dir(out.join("other")).unwrap();
    fs::write(
        out.join("other/helpers.py"),
        "MARK: str = 'other'\ndef f() -> int:\n    return 3\n",
    )
    .unwrap();
    let earlier = run("earlier");
    insta::allow_duplicates! {
        insta::assert_snapshot!(missing, @"
        before entry helpers
        1 bundled
        bundled True
        ");
        insta::assert_snapshot!(disk, @"2 disk True");
        insta::assert_snapshot!(earlier, @"3 other");
    }
}

fn caller_source(name: &str) -> &'static str {
    match name {
        "missing" => {
            "import sys\ntry:\n    import helpers\nexcept ModuleNotFoundError as error:\n    print('before entry', error.name)\nimport app\nprint(app.run(), sys.modules['helpers'].MARK)\nimport helpers\nprint(helpers.MARK, sys.modules['helpers'] is helpers)\n"
        }
        "disk" => {
            "import sys\nimport helpers\nimport app\nprint(app.run(), sys.modules['helpers'].MARK, sys.modules['helpers'] is helpers)\n"
        }
        _ => {
            "import os\nimport sys\nsys.path.insert(0, os.path.join(os.path.dirname(__file__), 'other'))\nimport app\nprint(app.run(), sys.modules['helpers'].MARK)\n"
        }
    }
}
