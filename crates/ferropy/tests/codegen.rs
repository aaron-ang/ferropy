use std::{
    fs,
    process::{Command, Output},
};

use indoc::indoc;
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

fn emit(source: &str) -> (TempDir, Output) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("input.py"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ferropy"))
        .current_dir(dir.path())
        .args(["--emit-rust", "input.py"])
        .output()
        .unwrap();
    (dir, output)
}

fn compare(snapshot: &str, source: &str, expected: &str) {
    let (dir, output) = emit(source);
    assert!(
        output.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let dir = dir.path();
    let python = run(Command::new("python3").arg(dir.join("input.py")));
    assert_eq!(python, expected, "{source}");

    let rust = String::from_utf8(output.stdout).unwrap();
    fs::write(dir.join("output.rs"), &rust).unwrap();
    let binary = dir.join("output");
    run(Command::new("rustc")
        .arg("--edition=2024")
        .arg(dir.join("output.rs"))
        .arg("-o")
        .arg(&binary));
    assert_eq!(run(&mut Command::new(binary)), python, "{source}");

    let python_source = source.strip_suffix('\n').unwrap_or(source);
    let rust_source = rust.strip_suffix('\n').unwrap_or(&rust);
    let translation = format!("```python\n{python_source}\n```\n\n```rust\n{rust_source}\n```");
    insta::assert_snapshot!(snapshot, translation);
}

fn reject(source: &str, reason: &str) {
    let (_dir, output) = emit(source);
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
    reject("print(-7 // 3)\n", "//");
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
    reject("print(9223372036854775808)\n", "outside i64");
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
    reject("print('abc'[0])\n", "unsupported");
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
