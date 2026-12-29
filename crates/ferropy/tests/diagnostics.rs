mod support;

#[path = "diagnostics/classes.rs"]
mod classes;
#[path = "diagnostics/effects.rs"]
mod execution_effects;

use std::{fmt::Write as _, fs, path::Path};

use indoc::indoc;

use support::Program;

fn report(program: impl Into<Program>) -> String {
    support::errors(&concise(program))
}

fn concise(program: impl Into<Program>) -> String {
    support::rejection(program, &["--output-format", "concise"])
}

fn fallback_notes(program: impl Into<Program>) -> String {
    fallback_notes_from(&concise(program))
}

fn fallback_notes_from(output: &str) -> String {
    output
        .lines()
        .filter_map(|line| line.split_once(" info[fallback] "))
        .fold(String::new(), |mut notes, (position, message)| {
            writeln!(notes, "{position} {message}").unwrap();
            notes
        })
}

fn full_report(source: &str) -> String {
    support::rejection(source, &[])
}

#[test]
fn all_ty_errors() {
    let errors = report(indoc! {"
        def double(n: int) -> int:
            return n * 2

        print(1)
        x = double('a')
        y = double('b')
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:5:12: error[invalid-argument-type] Argument to function `double` is incorrect: Expected `int`, found `Literal["a"]`
    input.py:6:12: error[invalid-argument-type] Argument to function `double` is incorrect: Expected `int`, found `Literal["b"]`
    "#);
    insta::assert_snapshot!(report(include_str!("fixtures/type_error.py")), @r#"input.py:5:17: error[invalid-argument-type] Argument to function `double` is incorrect: Expected `int`, found `Literal["three"]`"#);
}

#[test]
fn full_format_shows_code_frames() {
    let errors = full_report(indoc! {r#"
        def double(n: int) -> int:
            return n * 2


        print(double("a"))
    "#});
    insta::assert_snapshot!(errors, @r#"
    error[invalid-argument-type]: Argument to function `double` is incorrect
     --> input.py:5:14
      |
    5 | print(double("a"))
      |              ^^^ Expected `int`, found `Literal["a"]`
    info: Function defined here
     --> input.py:1:5
      |
    1 | def double(n: int) -> int:
      |     ^^^^^^ ------ Parameter declared here
    2 |     return n * 2
      |

    info[execution-effects]: Execution effects of initialization of `__main__`: has unproven calls or cleanup (unresolved call); single-threaded Rust execution is not established
     --> input.py:5:1
      |
    5 | print(double("a"))
      | ^^^^^^^^^^^^^^^^^^

    info[fallback]: the top level of `__main__` needs the interpreter: ty cannot prove its types
     --> input.py:5:14
      |
    5 | print(double("a"))
      |              ^^^
    "#);
}

// The filter drops notes by their severity and code, not by their text.
#[test]
fn errors_keep_messages_that_quote_fallback_notes() {
    insta::assert_snapshot!(report("print(eval(' info[fallback] '))\n"), @"input.py:1:7: error[dynamic-type] `eval(' info[fallback] ')` has type Any");
}

const MIXED: &str = include_str!("fixtures/mixed.py");

#[test]
fn mixed_reports_each_error_once() {
    let files = [("input.py", MIXED)];
    let full = concise(files);
    assert!(full.contains(" info[fallback] "), "{full}");
    assert_eq!(full, concise(files), "reports differ between runs");
    insta::assert_snapshot!(support::errors(&full), @r#"
    input.py:1:8: error[unsupported-syntax] importing `json` from outside the source root is not supported yet
    input.py:4:25: error[unsupported-type] `range` has type range
    input.py:11:5: error[missing-annotation] unannotated return for `untyped`
    input.py:11:13: error[missing-annotation] unannotated parameter `x`
    input.py:15:10: error[dynamic-type] `json.loads("{}")` has type Any
    "#);
}

#[test]
fn starred_arguments_are_rejected() {
    let errors = report(indoc! {"
        def f(a: int, b: int) -> int:
            return a + b

        xs = [1, 2]
        t = (1,)
        print(f(*xs), isinstance(*t, int), isinstance(1, *(int,)))
        for i in range(*t):
            print(i)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:6:26: error[unsupported-syntax] starred argument is not supported yet
    input.py:6:50: error[unsupported-syntax] starred argument is not supported yet
    input.py:7:16: error[unsupported-syntax] starred argument is not supported yet
    ");
}

#[test]
fn unsupported_constructs_in_source_order() {
    let errors = report(indoc! {r#"
        ys = [v * 2 for v in [1, 2]]
        g = lambda v: v
        print(f"{1:>3}", file=None)
        s = ...
        class P:
            pass
        n = 2 @ 3
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:2:12: error[dynamic-type] `v` has type Unknown
    input.py:3:18: error[unsupported-syntax] keyword argument is not supported yet
    input.py:4:5: error[unsupported-syntax] `...` literal is not supported
    input.py:7:5: error[unsupported-operator] Operator `@` is not supported between objects of type `Literal[2]` and `Literal[3]`
    input.py:7:5: error[unsupported-syntax] `@` operator is not supported
    ");
}

#[test]
fn emitter_rejections_report_in_one_run() {
    let errors = report(indoc! {"
        def f() -> int:
            return n

        n = 1
        xs = [1, 2]
        print('1'.isdigit())
        xs.__setitem__(0, 1)
        y = divmod(7, 2)
        while len(xs) < 1:
            m = 1
            break
        print(m)
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:6:7: error[unsupported-operation] method `isdigit` of `Literal["1"]` is not supported
    input.py:7:1: error[unsupported-operation] method `__setitem__` of `list[int]` is not supported
    input.py:8:5: error[unsupported-operation] builtin `divmod` is not supported yet
    input.py:12:7: error[possibly-unbound] reading `m` before every path assigns it is not supported
    "#);
}

#[test]
fn rejected_statements_poison_their_names() {
    let errors = report(indoc! {"
        xs = [2, 1]
        a, b = xs.__setitem__(0, 1), 1
        print(a)
        print(b)
    "});
    insta::assert_snapshot!(errors, @"input.py:2:8: error[unsupported-operation] method `__setitem__` of `list[int]` is not supported");
}

fn report_on(program: impl Into<Program>, release: &str) -> String {
    support::errors(&support::rejection(
        program,
        &["--output-format", "concise", "--python-version", release],
    ))
}

#[test]
fn lazy_imports_are_rejected_without_second_errors() {
    let errors = report_on(
        [
            (
                "input.py",
                indoc! {"
                    lazy import util
                    lazy from util import f
                    print(util.g())
                    print(f())
                "},
            ),
            (
                "util.py",
                indoc! {"
                    def f() -> int:
                        return 1


                    def g() -> int:
                        return 2
                "},
            ),
        ],
        "3.15",
    );
    insta::assert_snapshot!(errors, @"
    input.py:1:1: error[unsupported-syntax] `lazy import` statement is not supported yet
    input.py:2:1: error[unsupported-syntax] `lazy from` import statement is not supported yet
    ");
}

#[test]
fn lazy_modules_binding_is_rejected_from_315() {
    let program = [
        (
            "input.py",
            indoc! {"
                def listed() -> None:
                    global __lazy_modules__
                    __lazy_modules__ = ['util']

                __lazy_modules__ = ['util']
                if len('a') == 1:
                    __lazy_modules__ = []
                import util
                print(util.f())
            "},
        ),
        ("util.py", "def f() -> int:\n    return 1\n"),
    ];
    insta::assert_snapshot!(report_on(program, "3.15"), @"
    input.py:3:5: error[unsupported-syntax] `__lazy_modules__` is not supported yet
    input.py:5:1: error[unsupported-syntax] `__lazy_modules__` is not supported yet
    input.py:7:5: error[unsupported-syntax] `__lazy_modules__` is not supported yet
    ");
}

#[test]
fn lazy_modules_binding_is_a_variable_before_315() {
    let dir = support::tempdir();
    Program::from([
        (
            "input.py",
            indoc! {"
                __lazy_modules__ = ['util']
                import util
                print(util.f())
            "},
        ),
        ("util.py", "def f() -> int:\n    return 1\n"),
    ])
    .write(dir.path());
    let output = support::ferropy(dir.path())
        .args(["check", "--python-version", "3.14", "input.py"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn unused_function_reports_annotations_not_reads() {
    let errors = report(indoc! {"
        print(1)
        def unused(x):
            print(x)
            return x
    "});
    insta::assert_snapshot!(errors, @"
    input.py:2:5: error[missing-annotation] unannotated return for `unused`
    input.py:2:12: error[missing-annotation] unannotated parameter `x`
    ");
}

#[test]
fn dynamic_union() {
    let errors = report(include_str!("fixtures/dynamic_union.py"));
    insta::assert_snapshot!(errors, @"
    input.py:4:21: error[dynamic-type] `int | Any` has type int | Any
    input.py:4:35: error[dynamic-type] `int | Any` has type int | Any
    ");
}

#[test]
fn combines_ty_and_mapping_errors() {
    let errors = report(indoc! {"
        print(missing)
        def f(x):
            return x
        values: range = range(0)
    "});
    // ty's unresolved name is not also reported as dynamic.
    insta::assert_snapshot!(errors, @"
    input.py:1:7: error[unresolved-reference] Name `missing` used when not defined
    input.py:2:5: error[missing-annotation] unannotated return for `f`
    input.py:2:7: error[missing-annotation] unannotated parameter `x`
    input.py:4:9: error[unsupported-type] `range` has type range
    input.py:4:17: error[unsupported-type] `range(0)` has type range
    ");
}

#[test]
fn unicode_columns_and_multiline_expressions() {
    let errors = report("é = 1; print(missing)\n");
    insta::assert_snapshot!(errors, @"input.py:1:14: error[unresolved-reference] Name `missing` used when not defined");
    let errors = report(indoc! {"
        x = range(
         2
        )
    "});
    insta::assert_snapshot!(errors, @r"input.py:1:5: error[unsupported-type] `range(\n 2\n)` has type range");
}

#[test]
fn syntax_errors_skip_type_inference() {
    // Nor do the fallback notes show: parser recovery invents statements.
    let errors = concise([(
        "input.py",
        indoc! {"
            def f(x):
                return x
            y = )
            z = )
        "},
    )]);
    insta::assert_snapshot!(errors, @"
    input.py:3:5: error[invalid-syntax] Expected an expression
    input.py:3:6: error[invalid-syntax] Expected a statement
    input.py:4:5: error[invalid-syntax] Expected an expression
    input.py:4:6: error[invalid-syntax] Expected a statement
    ");
}

#[test]
fn inspection_still_accepts_mixed_types() {
    let output = support::ferropy(Path::new(env!("CARGO_MANIFEST_DIR")))
        .args(["check", "--dump-types", "tests/fixtures/mixed.py"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stderr, b"");
    let dump = String::from_utf8(output.stdout).unwrap();
    assert_eq!(dump.matches("Err(Dynamic)").count(), 4);
}

#[test]
fn checks_builtin_value_contexts() {
    let errors = report(indoc! {"
        def f(x):
            for i in range(x):
                print(x)
        y = abs(len(range(2)))
        z = range(2)
    "});
    // Reads of the unannotated parameter repeat its missing annotation.
    // Only `for` headers consume a range without a value type.
    insta::assert_snapshot!(errors, @"
    input.py:1:5: error[missing-annotation] unannotated return for `f`
    input.py:1:7: error[missing-annotation] unannotated parameter `x`
    input.py:4:13: error[unsupported-type] `range(2)` has type range
    input.py:5:5: error[unsupported-type] `range(2)` has type range
    ");
}

#[test]
fn unpacking_target_inherits_value_error() {
    let errors = report(indoc! {"
        def f(x):
            a, b = x
            return a
    "});
    insta::assert_snapshot!(errors, @"
    input.py:1:5: error[missing-annotation] unannotated return for `f`
    input.py:1:7: error[missing-annotation] unannotated parameter `x`
    ");
}

#[test]
fn subscript_unpacking_without_inferred_types() {
    insta::assert_snapshot!(report(indoc! {r#"
        ys = ["", ""]
        for ys[0], b in ["xy"]:
            print(ys)
    "#}), @"input.py:2:5: error[unsupported-syntax] subscript assignment target without an inferred container type is not supported");
    insta::assert_snapshot!(report(indoc! {r#"
        ys = ["", ""]
        for (ys[0], b), c in [("xy", 1)]:
            print(ys)
    "#}), @"input.py:2:6: error[unsupported-syntax] subscript assignment target without an inferred container type is not supported");
    insta::assert_snapshot!(report(indoc! {r#"
        ys = ["", ""]
        for ys[1 @ 2], b in ["xy"]:
            print(ys)
    "#}), @"
    input.py:2:5: error[unsupported-syntax] subscript assignment target without an inferred container type is not supported
    input.py:2:8: error[unsupported-syntax] `@` operator is not supported
    ");
}

#[test]
fn dynamic_annotations_report_once() {
    let errors = report(indoc! {"
        from typing import Any
        def f(x: Any | int) -> int:
            if x:
                print(x)
            return 1
        def g(y) -> int:
            if y:
                print(y)
            return 2
    "});
    insta::assert_snapshot!(errors, @"
    input.py:2:10: error[dynamic-type] `Any | int` has type Any | int
    input.py:6:7: error[missing-annotation] unannotated parameter `y`
    ");
}

#[test]
fn comprehension_reported_as_construct() {
    let errors = report(indoc! {"
        def f(n: int) -> None:
            print(enumerate(i for i in range(n) if n))
    "});
    insta::assert_snapshot!(errors, @"
    input.py:2:11: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    ");
}

#[test]
fn unpacking_in_a_comprehension_is_rejected() {
    let errors = report_on(
        indoc! {"
            def f(xs: list[list[int]]) -> None:
                a = [*x for x in xs]
                b = {*x for x in xs}
                c = (*x for x in xs)
                for y in (*x for x in xs):
                    print(y)
                print(sum((*x for x in xs)))
                total: list[int] = []
                total += (*x for x in xs)
                print(a, b, total)
        "},
        "3.15",
    );
    insta::assert_snapshot!(errors, @"
    input.py:2:9: error[unsupported-syntax] unpacking in a comprehension is not supported
    input.py:3:9: error[unsupported-syntax] unpacking in a comprehension is not supported
    input.py:4:9: error[unsupported-syntax] unpacking in a comprehension is not supported
    input.py:5:14: error[unsupported-syntax] unpacking in a comprehension is not supported
    input.py:7:15: error[unsupported-syntax] unpacking in a comprehension is not supported
    input.py:9:14: error[unsupported-syntax] unpacking in a comprehension is not supported
    ");
}

#[test]
fn iter_with_sentinel_is_rejected_by_name() {
    let errors = report(indoc! {"
        def tick() -> int:
            return 1
        def main() -> None:
            for v in iter(tick, 1):
                print(v)
    "});
    insta::assert_snapshot!(errors, @"input.py:4:14: error[unsupported-operation] `iter` with a sentinel is not supported");
}

#[test]
fn union_operands_need_narrowing() {
    let errors = report(indoc! {"
        def size(x: str | list[int]) -> int:
            return len(x)

        def show(x: str | list[str]) -> None:
            print(x[0])

        def has(xs: list[str] | str) -> bool:
            return 'a' in xs

        print(size('ab'), has('a'), isinstance(1, type(None)))
        show('a')
    "});
    insta::assert_snapshot!(errors, @"
    input.py:2:16: error[unsupported-union] `x` has union type str | list[int] where it needs one type
    input.py:5:11: error[unsupported-union] `x` has union type str | list[str] where it needs one type
    input.py:8:19: error[unsupported-union] `xs` has union type list[str] | str where it needs one type
    input.py:10:43: error[unsupported-class] `type(None)` is not a class that isinstance supports
    ");
}

#[test]
fn cascades_report_their_cause_once() {
    // An unsupported annotation covers reads of its target.
    insta::assert_snapshot!(report(indoc! {"
        from typing import Any
        x: Any = 1
        print(x)
    "}), @"input.py:2:4: error[dynamic-type] `Any` has type Any");
    // One report covers an attribute chain.
    insta::assert_snapshot!(report(indoc! {"
        import os.path
        print(os.path.sep)
    "}), @"
    input.py:1:8: error[unsupported-syntax] importing `os.path` from outside the source root is not supported yet
    input.py:2:7: error[unsupported-syntax] attribute access is not supported yet
    ");
    // ty's error at an iterable covers reads of the loop targets.
    insta::assert_snapshot!(report(indoc! {"
        xs = [1, 2]
        for i, (a, b) in xs:
            print(i, a + b)
    "}), @"input.py:2:18: error[not-iterable] Object of type `int` is not iterable");
    insta::assert_snapshot!(report(indoc! {"
        for [a] in range(3):
            print(a)
    "}), @"
    input.py:1:5: error[unsupported-syntax] `for` loop over `range` with a target other than a name is not supported
    input.py:1:12: error[not-iterable] Object of type `int` is not iterable
    ");
}

#[test]
fn rejected_branch_assignments_stay_possibly_unbound() {
    let errors = report(indoc! {"
        xs = [1]
        if xs:
            y = '1'.isdigit()
        print(y)
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:3:9: error[unsupported-operation] method `isdigit` of `Literal["1"]` is not supported
    input.py:4:7: error[possibly-unbound] reading `y` before every path assigns it is not supported
    "#);
}

#[test]
fn warnings_do_not_reject() {
    let dir = support::tempdir();
    fs::write(
        dir.path().join("input.py"),
        indoc! {"
            x = 1  # ty: ignore[invalid-assignment]
            print(x)
        "},
    )
    .unwrap();
    let output = support::ferropy(dir.path())
        .args(["check", "input.py"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn rejected_names_do_not_hide_other_rejections() {
    // A rejection in one branch does not poison a sibling branch.
    let errors = report(indoc! {r#"
        def f(c: bool, n: int) -> int:
            x = 1
            if c:
                x = "a%d" % n
            else:
                print("b%d" % x)
            return 1


        print(f(True, 1))
    "#});
    // A read of a rejected name goes on to the statement's other rejections.
    insta::assert_snapshot!(errors, @r#"
    input.py:4:13: error[unsupported-operation] `%` between `Literal["a%d"]` and `int` is not supported
    input.py:6:15: error[unsupported-operation] `%` between `Literal["b%d"]` and `Literal[1]` is not supported
    "#);
    let errors = report(indoc! {r#"
        def f(n: int) -> int:
            x = "a%d" % n
            return len(x) + '1'.isdigit()


        print(f(1))
    "#});
    insta::assert_snapshot!(errors, @r#"
    input.py:2:9: error[unsupported-operation] `%` between `Literal["a%d"]` and `int` is not supported
    input.py:3:21: error[unsupported-operation] method `isdigit` of `Literal["1"]` is not supported
    "#);
}

// Class reports cover implicit parameters and decorators, including nested
// reads. Check each method's remaining constructs separately.
#[test]
fn class_bodies_report_type_errors() {
    let errors = report(indoc! {"
        import json

        FLAG: bool = True


        class A:
            data = json.loads('{}')

            def plain(self, x) -> int:
                return x

            @staticmethod
            def static(x) -> int:
                return x

            @classmethod
            def build(cls) -> int:
                def inner() -> int:
                    return 1

                return inner()

            class B:
                def nested(self):
                    return json.loads('[]')

            if FLAG:
                def guarded(self) -> int:
                    def reads() -> None:
                        print(self)

                    reads()
                    return 1

            async def waits(self) -> None:
                pass

            def spread(self, *args: int) -> int:
                return len(args)

            def keyed(self, *, key: int) -> int:
                return key

            @staticmethod
            def decorated(*args: int) -> int:
                return len(args)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:1:8: error[unsupported-syntax] importing `json` from outside the source root is not supported yet
    input.py:7:12: error[dynamic-type] `json.loads('{}')` has type Any
    input.py:9:21: error[missing-annotation] unannotated parameter `x`
    input.py:13:16: error[missing-annotation] unannotated parameter `x`
    input.py:18:13: error[unsupported-syntax] nested function is not supported yet
    input.py:23:11: error[unsupported-syntax] class defined in a class is not supported yet
    input.py:24:13: error[missing-annotation] unannotated return for `nested`
    input.py:25:20: error[dynamic-type] `json.loads('[]')` has type Any
    input.py:27:5: error[unsupported-syntax] class body statement other than an assignment to a name is not supported
    input.py:35:15: error[unsupported-syntax] `async` function is not supported
    ");
}

#[test]
fn statement_reports_cover_their_headers() {
    let errors = report(indoc! {"
        import functools


        @functools.cache
        def f() -> int:
            return 1


        class A(metaclass=type):
            pass
    "});
    insta::assert_snapshot!(errors, @"
    input.py:1:8: error[unsupported-syntax] importing `functools` from outside the source root is not supported yet
    input.py:4:2: error[unsupported-syntax] a function the program does not define as a value is not supported yet
    input.py:9:9: error[unsupported-syntax] keyword argument of a class is not supported yet
    ");
}

#[test]
fn emitter_rejections_report_with_type_errors() {
    let errors = report(indoc! {r#"
        def wrong() -> int:
            return "a"


        def is_digit() -> bool:
            return '1'.isdigit()


        values = range(1)
        print("a%d" % len([1]))
    "#});
    insta::assert_snapshot!(errors, @r#"
    input.py:2:12: error[invalid-explicit-return] Return type does not match returned value: expected `int`, found `Literal["a"]`
    input.py:6:12: error[unsupported-operation] method `isdigit` of `Literal["1"]` is not supported
    input.py:9:10: error[unsupported-type] `range(1)` has type range
    input.py:10:7: error[unsupported-operation] `%` between `Literal["a%d"]` and `int` is not supported
    "#);
}

#[test]
fn rejected_statements_report_once() {
    let errors = report(indoc! {"
        pair = range(2)
        a, b = pair
        print(a, b, '1'.isdigit())
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:1:8: error[unsupported-type] `range(2)` has type range
    input.py:3:13: error[unsupported-operation] method `isdigit` of `Literal["1"]` is not supported
    "#);
}

#[test]
fn emitter_rejections_report_across_modules() {
    let errors = report([
        (
            "input.py",
            indoc! {"
                import util

                print(len(util.ITEMS))
                print('1'.isdigit())
            "},
        ),
        (
            "util.py",
            indoc! {"
                ITEMS = range(1)
                print('a%d' % len([1]))
            "},
        ),
    ]);
    insta::assert_snapshot!(errors, @r#"
    input.py:4:7: error[unsupported-operation] method `isdigit` of `Literal["1"]` is not supported
    util.py:1:9: error[unsupported-type] `range(1)` has type range
    util.py:2:7: error[unsupported-operation] `%` between `Literal["a%d"]` and `int` is not supported
    "#);
}

#[test]
fn rejected_signatures_keep_emitter_rejections() {
    let errors = report(indoc! {"
        def f[*Ts](x: int) -> int:
            return x


        print(f(1))
        print('1'.isdigit())
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:1:5: error[unsupported-syntax] `TypeVarTuple` type parameter is not supported
    input.py:6:7: error[unsupported-operation] method `isdigit` of `Literal["1"]` is not supported
    "#);
}

#[test]
fn duplicate_functions_keep_the_first_signature() {
    let errors = report(indoc! {"
        def f(a: int, b: int) -> int:
            return a


        def f(a: int) -> int:
            print('1'.isdigit())
            return a


        print(f(1))
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:5:5: error[unsupported-syntax] redefinition of function `f` is not supported
    input.py:6:11: error[unsupported-operation] method `isdigit` of `Literal["1"]` is not supported
    "#);
}

#[test]
fn rejected_signatures_keep_rejections_in_their_bodies() {
    let errors = report(indoc! {"
        def f(x):
            print('1'.isdigit())
            return x
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:1:5: error[missing-annotation] unannotated return for `f`
    input.py:1:7: error[missing-annotation] unannotated parameter `x`
    input.py:2:11: error[unsupported-operation] method `isdigit` of `Literal["1"]` is not supported
    "#);
}

#[test]
fn compound_headers_report_with_their_bodies() {
    let errors = report(indoc! {"
        if '1'.isdigit():
            items = range(1)
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:1:4: error[unsupported-operation] method `isdigit` of `Literal["1"]` is not supported
    input.py:2:13: error[unsupported-type] `range(1)` has type range
    "#);
}

#[test]
fn fallback_spreads_to_callers_and_uses() {
    let notes = fallback_notes([(
        "input.py",
        indoc! {"
            def rejected(x):
                return x


            def caller() -> None:
                rejected(1)


            def user() -> None:
                f = rejected


            def native() -> int:
                return 1


            def chained() -> None:
                caller()


            print(native())
            chained()
        "},
    )]);
    insta::assert_snapshot!(notes, @"
    input.py:1:5: `rejected` needs the interpreter: ty cannot prove its types
    input.py:5:5: `caller` needs the interpreter: it calls `rejected`, which needs the interpreter
    input.py:9:5: `user` needs the interpreter: it uses `rejected`, which needs the interpreter
    input.py:17:5: `chained` needs the interpreter: it calls `caller`, which needs the interpreter
    input.py:22:1: the top level of `__main__` needs the interpreter: it calls `chained`, which needs the interpreter
    ");
}

#[test]
fn rejected_nested_functions_fall_back_with_their_outer_function() {
    let notes = fallback_notes([(
        "input.py",
        indoc! {"
            def outer(n: int) -> int:
                if n > 0:
                    def helper() -> int:
                        return n

                def rejected() -> int:
                    return helper() + n

                return rejected()


            def native(n: int) -> int:
                def accepted() -> int:
                    return n

                return accepted()


            print(outer(1), native(2))
        "},
    )]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    input.py:1:5: `outer` needs the interpreter: a nested function
    input.py:12:5: `native` needs the interpreter: a nested function
    ");
}

#[test]
fn fallback_spreads_across_modules() {
    let notes = fallback_notes([
        (
            "input.py",
            indoc! {"
                import util
                from util import wrapper


                def main() -> None:
                    print(util.helper())


                print(wrapper())
            "},
        ),
        (
            "util.py",
            indoc! {"
                def helper() -> int:
                    items = range(1)
                    return 1


                def wrapper() -> int:
                    return helper()
            "},
        ),
    ]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    util.py:1:1: the top level of `util` needs the interpreter: a module's top level
    ");
}

#[test]
fn fallback_covers_emitter_rejections() {
    let notes = fallback_notes([(
        "input.py",
        indoc! {"
            def is_digit() -> bool:
                return '1'.isdigit()


            print(is_digit())
        "},
    )]);
    insta::assert_snapshot!(notes, @"input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level");
}

#[test]
fn full_format_marks_fallback_causes() {
    let errors = full_report(indoc! {"
        def rejected(x):
            return x


        def caller() -> None:
            rejected(1)


        caller()
    "});
    insta::assert_snapshot!(errors, @"
    error[missing-annotation]: unannotated return for `rejected`
     --> input.py:1:5
      |
    1 | def rejected(x):
      |     ^^^^^^^^
    2 |     return x
      |

    error[missing-annotation]: unannotated parameter `x`
     --> input.py:1:14
      |
    1 | def rejected(x):
      |              ^
    2 |     return x
      |

    error[dynamic-type]: `rejected(1)` has type Unknown
     --> input.py:6:5
      |
    5 | def caller() -> None:
    6 |     rejected(1)
      |     ^^^^^^^^^^^

    info[fallback]: `rejected` needs the interpreter: ty cannot prove its types
     --> input.py:1:5
      |
    1 | def rejected(x):
      |     ^^^^^^^^
    2 |     return x
      |

    info[execution-effects]: Execution effects of initialization of `__main__`: has unproven calls or cleanup (destruction or deferred cleanup); single-threaded Rust execution is not established
     --> input.py:1:13
      |
    1 | def rejected(x):
      |             ^^^
    2 |     return x
      |

    info[execution-effects]: Execution effects of the body of `caller`: has unproven calls or cleanup (destruction or deferred cleanup); single-threaded Rust execution is not established
     --> input.py:1:13
      |
    1 | def rejected(x):
      |             ^^^
    2 |     return x
      |

    info[execution-effects]: Execution effects of the body of `rejected`: has unproven calls or cleanup (unresolved binding); single-threaded Rust execution is not established
     --> input.py:2:12
      |
    1 | def rejected(x):
    2 |     return x
      |            ^

    info[fallback]: `caller` needs the interpreter: it calls `rejected`, which needs the interpreter
     --> input.py:5:5
      |
    5 | def caller() -> None:
      |     ^^^^^^
    6 |     rejected(1)
      |     --------

    info[fallback]: the top level of `__main__` needs the interpreter: it calls `caller`, which needs the interpreter
     --> input.py:9:1
      |
    9 | caller()
      | ^^^^^^
    ");
}

#[test]
fn fallback_keeps_errors_on_native_calls() {
    let notes = fallback_notes([(
        "input.py",
        indoc! {"
            def items() -> list[int]:
                return [1]


            def user() -> None:
                s = range(len(items()))


            user()
        "},
    )]);
    insta::assert_snapshot!(notes, @"input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level");
}

#[test]
fn fallback_spreads_to_readers_of_fallen_top_levels() {
    let notes = fallback_notes([(
        "input.py",
        indoc! {"
            def rejected() -> int:
                items = range(1)
                return 1


            X = rejected()


            def reader() -> int:
                return X
        "},
    )]);
    insta::assert_snapshot!(notes, @"input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level");
}

#[test]
fn fallback_spreads_to_readers_of_global_rebindings() {
    let notes = fallback_notes([(
        "input.py",
        indoc! {"
            x = 1


            async def setter() -> None:
                global x
                x = 2


            def reader() -> int:
                return x
        "},
    )]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    input.py:4:11: `setter` needs the interpreter: an `async` function
    ");
}

#[test]
fn fallback_follows_globals_across_modules() {
    let notes = fallback_notes([
        (
            "input.py",
            indoc! {"
                import util
                from util import X


                def imported() -> str:
                    return X


                def attribute() -> str:
                    return util.Y
            "},
        ),
        ("util.py", "X, Y = 'a'.upper(), 'b'\n"),
    ]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    util.py:1:1: the top level of `util` needs the interpreter: a module's top level
    ");
}

#[test]
fn fallback_ignores_scopes_that_shadow_rejected_globals() {
    let notes = fallback_notes([(
        "input.py",
        indoc! {"
            a, b = 'a'.upper(), 'b'


            def assigned() -> str:
                a = 'x'
                return a


            def parameter(a: str) -> str:
                return a


            def reader() -> str:
                return a
        "},
    )]);
    insta::assert_snapshot!(notes, @"input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level");
}

#[test]
fn fallback_spreads_through_classes_and_decorators() {
    let notes = fallback_notes([(
        "input.py",
        indoc! {"
            class C:
                def m(self) -> int:
                    return 1


            def deco(fn):
                return fn


            @deco
            def decorated() -> int:
                return 1


            def method() -> int:
                return C().m()


            def caller() -> int:
                return decorated()
        "},
    )]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    input.py:6:5: `deco` needs the interpreter: ty cannot prove its types
    input.py:11:5: `decorated` needs the interpreter: it uses `deco`, which needs the interpreter
    input.py:19:5: `caller` needs the interpreter: it calls `decorated`, which needs the interpreter
    ");
}

#[test]
fn fallback_records_names_that_decorators_bind() {
    let notes = fallback_notes([(
        "input.py",
        indoc! {"
            class C:
                pass


            @(d := C)
            def f() -> int:
                return 1


            def reader() -> None:
                print(d)
        "},
    )]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    input.py:6:5: `f` needs the interpreter: ty cannot prove its types
    ");
}

#[test]
fn fallback_spreads_through_star_imports() {
    let notes = fallback_notes([
        (
            "input.py",
            indoc! {"
                from util import *


                def reader() -> None:
                    print(X)
            "},
        ),
        ("util.py", "X, Y = 'a'.upper(), 'b'\n"),
    ]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    util.py:1:1: the top level of `util` needs the interpreter: a module's top level
    ");
}

#[test]
fn fallback_assumes_external_star_imports_bind_every_global() {
    let notes = fallback_notes([(
        "input.py",
        indoc! {"
            from math import *


            def area(r: float) -> float:
                return pi * r * r


            def show() -> None:
                print(1)


            def double(n: int) -> int:
                return n * 2
        "},
    )]);
    insta::assert_snapshot!(notes, @"input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level");
}

#[test]
fn fallback_follows_external_star_imports_through_star_imports() {
    let notes = fallback_notes([
        (
            "input.py",
            indoc! {"
                from util import *


                def area() -> None:
                    r = pi
                    print(r)
            "},
        ),
        ("util.py", "from math import *\n"),
    ]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    util.py:1:1: the top level of `util` needs the interpreter: a module's top level
    ");
}

#[test]
fn fallback_follows_external_star_imports_through_named_imports() {
    let notes = fallback_notes([
        (
            "input.py",
            indoc! {"
                from util import pi


                def area() -> None:
                    r = pi
                    print(r)
            "},
        ),
        ("util.py", "from math import *\n"),
    ]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    util.py:1:1: the top level of `util` needs the interpreter: a module's top level
    ");
}

#[test]
fn fallback_records_module_attribute_stores() {
    let notes = fallback_notes([
        (
            "input.py",
            indoc! {"
                import util


                def reset() -> None:
                    util.X = 2


                def reader() -> int:
                    return util.X
            "},
        ),
        ("util.py", "X: int = 1\n"),
    ]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    util.py:1:1: the top level of `util` needs the interpreter: a module's top level
    ");
}

#[test]
fn fallback_spells_names_as_written_on_one_line() {
    let notes = fallback_notes([
        (
            "input.py",
            indoc! {"
                import util
                import util as u


                def aliased() -> int:
                    return u.h()


                def split() -> int:
                    return (util
                        .h)()
            "},
        ),
        (
            "util.py",
            indoc! {"
                def h() -> int:
                    items = range(1)
                    return 1
            "},
        ),
    ]);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    util.py:1:1: the top level of `util` needs the interpreter: a module's top level
    ");
}

#[test]
fn mixed_placement_notes_include_methods() {
    let notes = fallback_notes(include_str!("fixtures/mixed_placement.py"));
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    input.py:5:9: `Example.source` needs the interpreter: ty cannot prove its types
    ");
}

#[test]
fn rejected_operand_keeps_independent_emitter_rejections() {
    let errors = report(indoc! {"
        rejected = range(1)
        print(rejected, format(1), 'a'.isdigit())
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:1:12: error[unsupported-type] `range(1)` has type range
    input.py:2:17: error[unsupported-operation] builtin `format` is not supported yet
    input.py:2:28: error[unsupported-operation] method `isdigit` of `Literal["a"]` is not supported
    "#);
}

#[test]
fn recovery_does_not_emit_type_annotations_as_values() {
    insta::assert_snapshot!(report(indoc! {"
        def values() -> list[int]:
            xs: list[int] = [2 @ 70]
            return xs
    "}), @"
    input.py:2:22: error[unsupported-operator] Operator `@` is not supported between objects of type `Literal[2]` and `Literal[70]`
    input.py:2:22: error[unsupported-syntax] `@` operator is not supported
    ");
}

#[test]
fn independent_rejections_keep_comprehension_bindings() {
    insta::allow_duplicates! {
        for source in [
            "values = [format(x) for x in [1] if str(x).isdigit()]\n",
            "values = {format(x) for x in [1] if str(x).isdigit()}\n",
        ] {
            insta::assert_snapshot!(report(source), @"
            input.py:1:11: error[unsupported-operation] builtin `format` is not supported yet
            input.py:1:37: error[unsupported-operation] method `isdigit` of `str` is not supported
            ");
        }
    }
}

#[test]
fn rejected_module_value_reports_at_source() {
    let errors = report(Program::fixture("poisoned_imports", "input.py"));
    insta::assert_snapshot!(errors, @"
    helper.py:1:5: error[missing-annotation] unannotated return for `unknown`
    helper.py:1:13: error[missing-annotation] unannotated parameter `value`
    helper.py:5:9: error[dynamic-type] `unknown(3)` has type Unknown
    helper.py:6:10: error[unsupported-type] `range(1)` has type range
    ");
}

#[test]
fn free_threaded_placement_notes_keep_functions_on_source() {
    let output = support::rejection(
        include_str!("fixtures/mixed_placement.py"),
        &["--output-format", "concise", "--python-version", "3.14t"],
    );
    let notes = fallback_notes_from(&output);
    insta::assert_snapshot!(notes, @"
    input.py:1:1: the top level of `__main__` needs the interpreter: a module's top level
    input.py:2:9: `Example.native` needs the interpreter: a function on free-threaded Python
    input.py:5:9: `Example.source` needs the interpreter: ty cannot prove its types
    input.py:8:5: `native` needs the interpreter: a function on free-threaded Python
    ");
}

#[test]
fn int_of_a_value_that_is_not_text_or_a_number_is_rejected() {
    let errors = report(indoc! {"
        def convert(value: int | str) -> None:
            print(int(value))
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:2:11: error[unsupported-operation] `int` of a value that is not known to be a number, `str` or `bytes` is not supported
    "#);
}

#[test]
fn float_of_a_value_that_is_not_text_or_a_number_is_rejected() {
    let errors = report(indoc! {"
        def convert(value: int | str) -> None:
            print(float(value))
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:2:11: error[unsupported-operation] `float` of a value that is not known to be a number, `str` or `bytes` is not supported
    "#);
}
