use std::{
    env, fs,
    path::Path,
    process::{Command, Output},
    sync::OnceLock,
};

use indoc::indoc;
use serde_json::Value;
use tempfile::TempDir;

fn run(command: &mut Command) -> String {
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

// Every differential test runs against each supported CPython release. The
// first one also provides the source snapshot.
const PYTHONS: [&str; 5] = ["3.12", "3.11", "3.13", "3.14", "3.15"];

fn emit(source: &str, python: &str) -> (TempDir, Output) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("input.py"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ferropy"))
        .current_dir(dir.path())
        .args(["--emit-rust", "--python-version", python, "input.py"])
        .output()
        .unwrap();
    (dir, output)
}

// FERROPY_OPTIMIZED=1 builds generated programs and the runtime with
// optimizations, without rebuilding the compiler in release mode.
fn optimized() -> bool {
    env::var_os("FERROPY_OPTIMIZED").is_some_and(|value| value == "1")
}

// Ask Cargo for the locked artifacts once per profile. Dependency directories
// vary between Cargo versions and can contain stale builds.
fn runtime_args() -> &'static [String] {
    static ARGS: OnceLock<Vec<String>> = OnceLock::new();
    ARGS.get_or_init(|| {
        let mut cargo = Command::new(env!("CARGO"));
        cargo.args([
            "build",
            "--locked",
            "--offline",
            "--message-format=json",
            "-p",
            "ferropy-runtime",
        ]);
        let mut args = Vec::new();
        if optimized() {
            cargo.arg("--release");
            args.push("-Copt-level=3".to_owned());
        }
        for line in run(&mut cargo).lines() {
            let message: Value = serde_json::from_str(line).unwrap();
            let Some(files) = message["filenames"].as_array() else {
                continue;
            };
            for file in files
                .iter()
                .filter_map(Value::as_str)
                .filter(|f| Path::new(f).extension().is_some_and(|ext| ext == "rlib"))
            {
                if message["target"]["name"] == "ferropy_runtime" {
                    args.push(format!("--extern=ferropy_runtime={file}"));
                } else {
                    let dir = Path::new(file).parent().unwrap();
                    args.push(format!("-Ldependency={}", dir.display()));
                }
            }
        }
        args
    })
}

fn execute(source: &str, python: &str) -> (String, Output, Output) {
    let (dir, output) = emit(source, python);
    assert!(
        output.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let dir = dir.path();
    let interpreter = format!("python{python}");
    let python = Command::new(&interpreter)
        .arg(dir.join("input.py"))
        .output()
        .unwrap_or_else(|error| panic!("{interpreter} must be on PATH: {error}"));

    let rust = String::from_utf8(output.stdout).unwrap();
    fs::write(dir.join("output.rs"), &rust).unwrap();
    let binary = dir.join("output");
    run(Command::new("rustc")
        .args(runtime_args())
        .arg("--edition=2024")
        .arg(dir.join("output.rs"))
        .arg("-o")
        .arg(&binary));
    let native = Command::new(binary).output().unwrap();
    (rust, python, native)
}

fn compare_error(source: &str, class: &str) {
    for version in PYTHONS {
        let (_, python, native) = execute(source, version);
        assert_eq!(native.stdout, python.stdout, "{source} on {version}");
        for output in [python, native] {
            let message = String::from_utf8(output.stderr).unwrap();
            assert!(
                !output.status.success() && !message.contains("panicked"),
                "{message}"
            );
            assert!(
                message
                    .lines()
                    .last()
                    .unwrap()
                    .starts_with(&format!("{class}:")),
                "{version}: {message}"
            );
        }
    }
}

fn compare(snapshot: &str, source: &str, expected: &str) {
    let outputs = PYTHONS.map(|version| (version, expected));
    compare_versions(snapshot, source, &outputs);
}

// Compare each release's stdout with its own expectation. The first entry's
// source becomes the snapshot.
fn compare_versions(snapshot: &str, source: &str, outputs: &[(&str, &str)]) {
    let mut rust = None;
    for &(version, expected) in outputs {
        let (code, python, native) = execute(source, version);
        for output in [python, native] {
            assert!(
                output.status.success(),
                "{source} on {version}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                expected,
                "{source} on {version}"
            );
        }
        rust.get_or_insert(code);
    }
    let rust = rust.unwrap();

    let python_source = source.strip_suffix('\n').unwrap_or(source);
    let rust_source = rust.strip_suffix('\n').unwrap_or(&rust);
    let translation = format!("```python\n{python_source}\n```\n\n```rust\n{rust_source}\n```");
    insta::assert_snapshot!(snapshot, translation);
}

fn reject(source: &str, reason: &str) {
    let (_dir, output) = emit(source, PYTHONS[0]);
    assert!(
        !output.status.success() && output.stdout.is_empty(),
        "{source}"
    );

    let error = String::from_utf8(output.stderr).unwrap();
    let mut position = error
        .split_once("input.py:")
        .unwrap_or_else(|| panic!("{error}"))
        .1
        .split(':');

    for _ in 0..2 {
        assert!(
            position.next().unwrap().parse::<usize>().unwrap() > 0,
            "{error}"
        );
    }
    assert!(error.contains(reason), "{error}");
}

#[test]
fn smoke() {
    compare(
        "assignment",
        indoc! {"
            n = 7
            print(n)
        "},
        "7\n",
    );
    reject(
        indoc! {"
            print(1)
            print(missing)
        "},
        "unresolved-reference",
    );
}

#[test]
fn scalars() {
    compare(
        "string_reuse",
        indoc! {"
            def echo(s: str) -> str:
                return s
            s = 'café'
            print(echo(s) + s)
        "},
        "cafécafé\n",
    );
    compare(
        "float_widening",
        indoc! {"
            def half(x: float) -> float:
                return x / 2
            print(half(5))
            print(3 / 2)
        "},
        indoc! {"
            2.5
            1.5
        "},
    );
    compare(
        "arithmetic_precedence",
        indoc! {"
            print(2 + 3 * 4 == 14)
            print(not False)
        "},
        indoc! {"
            True
            True
        "},
    );
    reject(
        indoc! {"
            def f(x):
                return x
        "},
        "unannotated",
    );
}

#[test]
fn branches() {
    compare("fibonacci", include_str!("fixtures/fib.py"), "89\n");
    compare(
        "short_circuit_and",
        indoc! {"
            def noisy() -> bool:
                print(1)
                return True
            print(False and noisy())
        "},
        "False\n",
    );
    compare(
        "elif",
        indoc! {"
            if False:
                print(1)
            elif True:
                print(2)
            else:
                print(3)
        "},
        "2\n",
    );
}

#[test]
fn loops() {
    compare(
        "while_countdown",
        indoc! {"
            n = 3
            while n > 0:
                n = n - 1
            print(n)
        "},
        "0\n",
    );
    compare(
        "range_bound_once",
        indoc! {"
            def end() -> int:
                print(9)
                return 3
            for i in range(end()):
                print(i)
        "},
        indoc! {"
            9
            0
            1
            2
        "},
    );
    compare(
        "descending_range",
        indoc! {"
            for i in range(3, 1):
                print(i)
            for i in range(4, 0, -2):
                print(i)
        "},
        indoc! {"
            4
            2
        "},
    );
    reject(
        indoc! {"
            for i in range(0, 3, 0):
                print(i)
        "},
        "zero",
    );
}

#[test]
fn numeric_edges() {
    compare(
        "numeric_edges",
        indoc! {"
            print(1e-5)
            print(1e20)
            print(9007199254740993 == 9007199254740992.0)
            print(9007199254740992.0 < 9007199254740993)
            print(9007199254740993 / 3)
            print(0 / -1)
        "},
        indoc! {"
            1e-05
            1e+20
            False
            True
            3002399751580331.0
            -0.0
        "},
    );
}

#[test]
fn signed_bounds() {
    compare(
        "signed_bounds",
        indoc! {"
            print(-9223372036854775808)
            for i in range(9223372036854775806, 9223372036854775807, 2):
                print(i)
        "},
        indoc! {"
            -9223372036854775808
            9223372036854775806
        "},
    );
}

#[test]
fn constant_returns() {
    compare(
        "constant_returns",
        indoc! {"
            def f() -> int:
                if True:
                    return g()
            def g() -> int:
                while True:
                    return 3
            print(f())
        "},
        "3\n",
    );
}

#[test]
fn local_bindings() {
    compare(
        "loop_accumulator",
        indoc! {"
            def total(n: int) -> int:
                s = 0
                for i in range(n):
                    s += i
                return s
            print(total(5))
        "},
        "10\n",
    );
    compare(
        "rust_keyword",
        indoc! {"
            if True:
                match = 1
            print(match)
        "},
        "1\n",
    );
    compare(
        "branch_local",
        indoc! {"
            def pick(b: bool) -> str:
                if b:
                    return 'a'
                else:
                    x = 'b'
                return x
            print(pick(False))
        "},
        "b\n",
    );
}

#[test]
fn annotated_initializer_keeps_its_value_type() {
    compare(
        "annotated_initializer",
        indoc! {"
            x: float = 3
            print(x)
            print(-x + 1)
        "},
        indoc! {"
            3
            -2
        "},
    );
}

#[test]
fn rejects_unsupported_code_before_writing_output() {
    reject(
        indoc! {"
            print(1)
            import json
        "},
        "unsupported statement",
    );
    reject(
        indoc! {"
            def f(x: int = 1) -> int:
                return x
        "},
        "default",
    );
    reject("print(1, end='')\n", "keyword");
    reject(
        indoc! {"
            n = 1
            def f() -> int:
                return n
        "},
        "global",
    );
    reject(
        indoc! {"
            for i in range(0):
                print(i)
            print(i)
        "},
        "unresolved-reference",
    );
    reject(
        indoc! {"
            while False:
                print(1)
            else:
                print(2)
        "},
        "loop else",
    );
    reject("print('abc'[1:])\n", "unsupported");
}

#[test]
fn assignment_after_partial_branch() {
    compare(
        "partial_branch_assignment",
        indoc! {"
            def f(b: bool) -> int:
                if b:
                    n = 1
                n = 2
                return n
            print(f(False))
        "},
        "2\n",
    );
}

#[test]
fn shadowed_builtins_and_loop_scope() {
    compare(
        "shadowed_print",
        indoc! {"
            def print(x: int) -> int:
                return x
            print(1)
        "},
        "",
    );
    reject(
        indoc! {"
            def range(n: int) -> str:
                return 'a'
            for i in range(2):
                print(i)
        "},
        "builtin range",
    );
    reject(
        indoc! {"
            for i in range(2):
                print(i)
            print(i)
        "},
        "unbound",
    );
    compare(
        "minimum_range_step",
        indoc! {"
            for i in range(2, -2, -9223372036854775808):
                print(i)
        "},
        "2\n",
    );
}

#[test]
fn short_circuit_and_nested_loops() {
    compare(
        "nested_loops",
        indoc! {"
            def noisy() -> bool:
                print(42)
                return True
            print(True or noisy())
            for i in range(2):
                for j in range(1, 3):
                    print(i * 10 + j)
        "},
        indoc! {"
            True
            1
            2
            11
            12
        "},
    );
}

#[test]
fn runtime_errors() {
    compare_error(
        indoc! {"
            def divide(x: int) -> float:
                print(x)
                return 1 / x
            print(divide(0))
        "},
        "ZeroDivisionError",
    );
    for expr in [
        "1 // zero",
        "1 % zero",
        "1.0 / zero",
        "2.5 // zero",
        "2.5 % zero",
        "2j / zero",
    ] {
        compare_error(&format!("zero = 0\nprint({expr})\n"), "ZeroDivisionError");
    }
    compare_error("print(round(1e999))\n", "OverflowError");
    compare_error(
        "x = 1\nfor i in range(4300):\n    x = x * 10\nprint(len('ok'))\nprint(x)\n",
        "ValueError",
    );
    compare_error("print(round(1e999 - 1e999))\n", "ValueError");
    compare_error(
        &format!("print(1{} / 1)\n", "0".repeat(400)),
        "OverflowError",
    );
}

#[test]
fn promoted_integers() {
    compare(
        "promotion",
        indoc! {"
            def inc(n: int) -> int:
                return n + 1
            x = 9223372036854775807
            x += 1
            print(x)
            print(-(-9223372036854775808))
            print(inc(x) * 2 - 1)
            print(0x1_0000_0000_0000_0000)
            print(18446744073709551617 > 18446744073709551616.0)
            for i in range(x, x + 2):
                print(i)
            x = inc(x)
            x += inc(x)
            print(x)
        "},
        indoc! {"
            9223372036854775808
            9223372036854775808
            18446744073709551617
            18446744073709551616
            True
            9223372036854775808
            9223372036854775809
            18446744073709551619
        "},
    );
}

#[test]
fn floor_and_round() {
    compare(
        "floor_and_round",
        indoc! {"
            print(-7 // 3)
            print(-7 % 3)
            print(7 // -3)
            print(7 % -3)
            print(-7 // -3)
            print(-9223372036854775808 // -1)
            print(1.0 // 0.1)
            print(4.0 % -2)
            print(-1 % 2.5)
            print(round(2.5))
            print(round(-3.5))
            print(round(2.675, 2))
            print(round(25, -1))
            print(round(-35.0, -1))
        "},
        "-3\n2\n-3\n-2\n2\n9223372036854775808\n9.0\n-0.0\n1.5\n2\n-4\n2.67\n20\n-40.0\n",
    );
}

#[test]
fn numeric_annotations() {
    compare(
        "numeric_annotations",
        indoc! {"
            def integer(x: int) -> int:
                return x
            def real(x: float) -> float:
                return x
            def identity(z: complex) -> complex:
                return z
            print(identity(real(integer(True))))
            print(identity(1))
            print(identity(1.5))
            print(identity(1 + 2j))
            print(real(2) + 1)
            print(identity(2j) * 3)
        "},
        "True\n1\n1.5\n(1+2j)\n3\n6j\n",
    );
}

#[test]
fn complex_numbers() {
    for expr in ["1j < 2", "1j % 2", "1j // 2"] {
        reject(&format!("print({expr})\n"), "unsupported-operator");
    }
    compare(
        "complex",
        indoc! {"
            z = complex(3, 4)
            print(z.real)
            print(z.imag)
            print(z.conjugate())
            print(abs(z))
            print((1 + 2j) * (3 - 4j))
            print((1 + 2j) / (3 - 4j))
            print(2j == complex(0, 2))
            print(-0j)
            print(complex(-0.0, -0.0))
            print(complex(1e300, 1e-6))
            print(complex(1e999, 1e999 - 1e999))
        "},
        "3.0\n4.0\n(3-4j)\n5.0\n(11+2j)\n(-0.2+0.4j)\nTrue\n(-0-0j)\n(-0-0j)\n(1e+300+1e-06j)\n(inf+nanj)\n",
    );
}

#[test]
fn unicode_strings() {
    compare(
        "unicode",
        indoc! {"
            s = 'aé🦀'
            print(len(s))
            print(s[1])
            print(s[-1])
            print(len('e\\u0301'))
        "},
        "3\né\n🦀\n2\n",
    );
    reject("print(''[0])\n", "index-out-of-bounds");
    for args in [
        "'', 0",
        "'abc', 3",
        "'abc', -4",
        "'a', 123456789012345678901234",
    ] {
        compare_error(
            &format!("def at(s: str, i: int) -> str:\n    return s[i]\nprint(at({args}))\n"),
            "IndexError",
        );
    }
}

#[test]
fn scalar_builtin_shadowing() {
    compare(
        "scalar_shadowing",
        indoc! {"
            def len(x: str) -> int:
                return 7
            def complex(x: int) -> int:
                return x
            def round(x: int) -> int:
                return x + 1
            def abs(x: int) -> int:
                return x - 1
            print(len('abc'))
            print(complex(2))
            print(round(4))
            print(abs(4))
        "},
        "7\n2\n5\n3\n",
    );
}

#[test]
fn numeric_evaluation_order() {
    compare(
        "numeric_order",
        indoc! {"
        def left() -> int:
            print(1)
            return 9223372036854775807
        def right() -> int:
            print(2)
            return 1
        print(left() + right())
        print(left() / right())
        print(left() > right())
    "},
        "1\n2\n9223372036854775808\n1\n2\n9.223372036854776e+18\n1\n2\nTrue\n",
    );
    let huge = format!("1{}", "0".repeat(400));
    let source =
        format!("x = {huge}\nprint(x / x)\nprint(-1 / x)\nprint(x % -3)\nprint(x > 1e308)\n");
    for version in PYTHONS {
        let (_, python, native) = execute(&source, version);
        assert!(python.status.success() && native.status.success());
        assert_eq!(python.stdout, native.stdout, "{version}");
    }
}

#[test]
fn bool_local_widens_to_number() {
    compare(
        "bool_widening",
        indoc! {"
            x: int = True
            print(x)
            x = 2
            print(x + 1)
            print('PyInt Op Complex64')
        "},
        "True\n3\nPyInt Op Complex64\n",
    );
}

#[test]
fn mixed_complex_arithmetic_follows_the_target_release() {
    let source = indoc! {"
        def scale(z: complex, x: float) -> complex:
            return z * x
        inf = 1e999
        print(scale(complex(inf, 0), 2.0))
        print(-1.0 * 0j)
        print(1.0 + complex(-0.0, -0.0))
        print(1.0 - 0j)
        print(complex(inf, inf) / 2.0)
        print(1 / complex(inf, 0))
        print(complex(inf, inf) * complex(1, 0))
    "};
    let before = "(inf+nanj)\n(-0+0j)\n(1+0j)\n(1+0j)\n(nan+nanj)\n0j\n(nan+nanj)\n";
    let after = "(inf+0j)\n(-0-0j)\n(1-0j)\n(1-0j)\n(inf+infj)\n-0j\n(inf+infj)\n";
    compare_versions(
        "mixed_complex",
        source,
        &[
            ("3.14", after),
            ("3.11", before),
            ("3.12", before),
            ("3.13", before),
            ("3.15", after),
        ],
    );
    compare_error("print(1j / 0)\n", "ZeroDivisionError");
}

#[test]
fn rejects_unsupported_python_versions() {
    for version in ["3.10", "3.16"] {
        let (_dir, output) = emit("print(1)\n", version);
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            !output.status.success() && error.contains("unsupported"),
            "{error}"
        );
    }
}
