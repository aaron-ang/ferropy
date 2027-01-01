use indoc::{formatdoc, indoc};

use crate::differential::{self, assert_translation};

const LATE: (&str, &str) = (
    "late.py",
    indoc! {"
        VALUE = 1


        def double(n: int) -> int:
            return n * 2
    "},
);

// A module that a function reads must be imported when the read runs. An
// import before any code that can call the module's functions needs no check.
#[test]
fn late_import() {
    assert_translation!([
        (
            "input.py",
            indoc! {"
                import early


                def total() -> int:
                    return early.BASE + late.VALUE + late.double(2) + double(1)


                print(early.BASE)
                import late
                from late import double

                print(total())
            "},
        ),
        ("early.py", "BASE = 100\n"),
        LATE,
    ]);
}

#[test]
fn reads_before_the_import_raise() {
    for entry in [
        indoc! {"
                def f() -> int:
                    return late.VALUE
            "},
        indoc! {"
                def f() -> int:
                    return late.double(1)
            "},
        indoc! {"
                def f() -> int:
                    return double(1)
            "},
    ] {
        let entry = formatdoc! {"
            {entry}

            print(f())
            import late
            from late import double
        "};
        differential::compare_error([("input.py", entry.as_str()), LATE]);
    }
    differential::compare_error([
        ("input.py", "import reader\n"),
        (
            "reader.py",
            indoc! {"
                    def f() -> int:
                        return late.VALUE


                    print(f())
                    import late
                "},
        ),
        LATE,
    ]);
}

// Python looks up a function where the code passes it, before the callee
// or the ordering call evaluates anything else.
#[test]
fn functions_passed_before_the_import_raise() {
    for entry in [
        indoc! {"
                from collections.abc import Callable


                def apply(g: Callable[[int], int]) -> int:
                    print('apply')
                    return 0


                def f() -> int:
                    return apply(late.double)
            "},
        indoc! {"
                from collections.abc import Callable


                def apply(g: Callable[[int], int]) -> int:
                    print('apply')
                    return 0


                def f() -> int:
                    return apply(double)
            "},
        indoc! {"
                def flag() -> bool:
                    print('flag')
                    return True


                def f() -> int:
                    return len(sorted([1], key=late.double, reverse=flag()))
            "},
        indoc! {"
                def flag() -> bool:
                    print('flag')
                    return True


                def f() -> int:
                    empty: list[int] = []
                    empty.sort(reverse=flag(), key=double)
                    return min(empty, default=0, key=double)
            "},
        indoc! {"
                def f() -> int:
                    return max(2, 1, key=double)
            "},
    ] {
        let entry = formatdoc! {"
            {entry}

            print(f())
            import late
            from late import double
        "};
        differential::compare_error([("input.py", entry.as_str()), LATE]);
    }
}

const HELPER: (&str, &str) = (
    "helper.py",
    indoc! {r#"
        print("helper runs")
        VALUE = 10


        def double(n: int) -> int:
            return n * 2
    "#},
);

// An import in a block or function runs the module's code on the first
// import that executes, and binds its names in the scope that runs it.
#[test]
fn block_imports() {
    differential::compare([
        (
            "input.py",
            indoc! {r#"
                def local(n: int) -> int:
                    import helper
                    from helper import VALUE, double
                    return helper.double(n) + double(VALUE)


                def later() -> int:
                    return helper.VALUE


                def maybe(flag: bool) -> int:
                    if flag:
                        from helper import double as twice
                        return twice(1)
                    return 0


                def tool() -> int:
                    from pkg.tools import triple
                    return triple(2)


                print("start", maybe(False))
                for i in range(3):
                    import helper
                    print(i, helper.VALUE)
                print(local(1), later(), maybe(True))

                if __name__ == "__main__":
                    import pkg.tools
                    print(pkg.tools.triple(1), tool())
            "#},
        ),
        HELPER,
        ("pkg/__init__.py", "print('pkg runs')\n"),
        (
            "pkg/tools.py",
            indoc! {"
                def triple(n: int) -> int:
                    import helper
                    return n * 3 + helper.VALUE - 10
            "},
        ),
    ]);
}

#[test]
fn skipped_block_imports_leave_the_module_unbound() {
    // A function reads a module that only a branch the program skips imports.
    differential::compare_error([
        (
            "input.py",
            indoc! {"
                    def flag() -> bool:
                        return False


                    def read() -> int:
                        return helper.VALUE


                    if flag():
                        import helper
                    print(read())
                "},
        ),
        HELPER,
    ]);
}

#[test]
fn rejects_unbound_reads_and_unsupported_block_imports() {
    // A module-level read needs an import on every path before it, and so
    // does a read in the function that imports.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                def flag() -> bool:
                    return False


                def f() -> int:
                    if flag():
                        import helper
                    return helper.VALUE


                def g() -> int:
                    if flag():
                        from helper import double
                    return double(1)


                if flag():
                    import helper
                print(helper.VALUE)
            "},
        ),
        HELPER,
    ]), @"
    input.py:8:12: error[possibly-unbound] reading `helper` before every path assigns it is not supported
    input.py:14:12: error[possibly-unbound] reading `double` before every path assigns it is not supported
    input.py:19:7: error[possibly-unbound] reading `helper` before every path assigns it is not supported
    ");
    // A call needs one function, whichever import ran.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                def flag() -> bool:
                    return False


                if flag():
                    from helper import double as g
                else:
                    from other import g
                print(g(1))
            "},
        ),
        HELPER,
        ("other.py", indoc! {"
            def g(n: int) -> int:
                return n
        "}),
    ]), @"input.py:9:7: error[unsupported-operation] calling `g`, which imports bind to different definitions is not supported");
    // The gate rejects a module the program cannot include, but accepts an
    // import cycle that an import in a function closes.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {r#"
                import a

                print(a.f())
                if __name__ == "__main__":
                    import doctest
                    doctest.testmod()
            "#},
        ),
        (
            "a.py",
            indoc! {"
                def f() -> int:
                    import b
                    return b.X
            "},
        ),
        ("b.py", indoc! {"
            import a

            X = 1
        "}),
    ]), @"input.py:5:12: error[unsupported-syntax] importing `doctest` from outside the source root is not supported yet");
}

// A module binds a name in a block only on some paths, and a package has a
// submodule attribute only once some import of the submodule finishes.
#[test]
fn rejects_reads_of_names_a_module_may_not_bind() {
    const BLOCK: (&str, &str) = (
        "block.py",
        indoc! {"
            def flag() -> bool:
                return False


            if flag():
                from helper import double
        "},
    );
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import block
                import pkg
                from block import double


                def load() -> None:
                    import pkg.sub


                print(block.double(1), pkg.sub.X)
            "},
        ),
        BLOCK,
        HELPER,
        ("pkg/__init__.py", ""),
        ("pkg/sub.py", "X = 1\n"),
    ]), @"
    input.py:3:19: error[unsupported-operation] importing `double`, which `block` binds in a block is not supported
    input.py:10:7: error[unsupported-operation] calling `double`, which `block` binds in a block is not supported
    input.py:10:24: error[possibly-unbound] reading submodule `pkg.sub` before every path imports it is not supported
    ");
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import pkg


                def load() -> None:
                    import pkg.sub


                print(pkg.sub.X)
            "},
        ),
        ("pkg/__init__.py", ""),
        ("pkg/sub.py", "X = 1\n"),
    ]), @"input.py:8:7: error[possibly-unbound] reading submodule `pkg.sub` before every path imports it is not supported");
    // A call of a name that a rejected statement imports is not reported again.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                def flag() -> bool:
                    return False


                if flag():
                    x = 1
                if x > 0:
                    import helper
                    from helper import double
                print(double(1), helper.VALUE)
            "},
        ),
        HELPER,
    ]), @"input.py:7:4: error[possibly-unbound] reading `x` before every path assigns it is not supported");
}

// What a module path or an imported name refers to can depend on which
// imports ran.
#[test]
fn rejects_names_whose_target_depends_on_the_path() {
    // A module that rebinds a function in a block may call either one.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import rebind
                from rebind import double as twice

                print(rebind.double(1), twice(1))
            "},
        ),
        (
            "rebind.py",
            indoc! {"
                from helper import double


                def flag() -> bool:
                    return False


                if flag():
                    from other import double
            "},
        ),
        HELPER,
        ("other.py", indoc! {"
            def double(n: int) -> int:
                return n
        "}),
    ]), @"
    input.py:2:20: error[unsupported-operation] importing `double`, which `rebind` binds in a block is not supported
    input.py:4:7: error[unsupported-operation] calling `double`, which `rebind` binds in a block is not supported
    ");
    // An import of `pkg.core` sets the attribute on the package, not on the
    // module that an aliased import binds to `pkg`. A module that another
    // imports in a block is not its submodule.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import util as pkg
                import pkg.core as c
                import lazy


                def read() -> int:
                    return pkg.core.X


                def load() -> None:
                    import util.core


                print(read(), c.X, lazy.helper.VALUE)
            "},
        ),
        (
            "lazy.py",
            indoc! {"
                def flag() -> bool:
                    return False


                if flag():
                    import helper
            "},
        ),
        HELPER,
        ("util/__init__.py", ""),
        ("util/core.py", "X = 2\n"),
        ("pkg/__init__.py", ""),
        ("pkg/core.py", "X = 1\n"),
    ]), @"
    input.py:7:12: error[possibly-unbound] reading submodule `pkg.core` before every path imports it is not supported
    input.py:14:20: error[possibly-unbound] reading `lazy.helper` before every path of `lazy` binds it is not supported
    ");
    insta::assert_snapshot!(differential::rejected([(
        "input.py",
        indoc! {"
            from typing import is_typeddict

            print(is_typeddict(1))
        "},
    )]), @"input.py:3:7: error[unsupported-operation] calling `is_typeddict`, which this module does not define is not supported");
}

// `TYPE_CHECKING` is `False` at runtime, so a module that only imports
// under it never runs, and an unused import of it changes nothing.
#[test]
fn imports_under_type_checking_like_cpython() {
    differential::compare([
        (
            "input.py",
            indoc! {"
                    from typing import TYPE_CHECKING

                    import quiet

                    if TYPE_CHECKING:
                        from typing import Any

                        from loud import VALUE


                    def checking() -> int:
                        if TYPE_CHECKING:
                            import loud
                        return 1


                    print(checking(), quiet.ANSWER)
                "},
        ),
        (
            "quiet.py",
            "from typing import TYPE_CHECKING\n\nANSWER = 42\n",
        ),
        ("loud.py", "print(\"loud ran\")\nVALUE = 1\n"),
    ]);
}

// ty types `TYPE_CHECKING` as `True` wherever its value flows and drops the
// code that runs when it is `False`, so only the test of an `if` that only
// imports names bound nowhere else may read it.
#[test]
fn rejects_reading_type_checking() {
    let errors = differential::rejected([
        (
            "input.py",
            indoc! {"
                from typing import TYPE_CHECKING
                from typing import TYPE_CHECKING as CHECKING

                x = 1
                if not TYPE_CHECKING:
                    x = 2
                if TYPE_CHECKING:
                    import helper
                else:
                    x = 3
                y = TYPE_CHECKING
                if TYPE_CHECKING:
                    from helper import x


                def checking() -> bool:
                    return TYPE_CHECKING


                print(x, y, checking())
            "},
        ),
        ("helper.py", "x = 1\n"),
    ]);
    let reading = "error[unsupported-syntax] reading `TYPE_CHECKING` other than in the test of an `if` that only imports is not supported";
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [
            "input.py:2:20: error[unsupported-syntax] importing `TYPE_CHECKING` under another name is not supported".to_owned(),
            format!("input.py:5:8: {reading}"),
            format!("input.py:7:4: {reading}"),
            format!("input.py:11:5: {reading}"),
            "input.py:12:4: error[unsupported-syntax] an `if TYPE_CHECKING:` that imports a name bound elsewhere is not supported".to_owned(),
            format!("input.py:17:12: {reading}"),
        ],
        "{errors}"
    );
    // ty takes any name `TYPE_CHECKING` as `True`, whatever binds it.
    let errors = differential::rejected([(
        "input.py",
        "TYPE_CHECKING = False\nx = 1\nwhile TYPE_CHECKING:\n    x = 2\nprint(x)\n",
    )]);
    assert_eq!(errors.trim_end(), format!("input.py:3:7: {reading}"));
    // A builtin or a second block binds the name when the block does not
    // run.
    let errors = differential::rejected([
        (
            "input.py",
            indoc! {"
                from typing import TYPE_CHECKING

                if TYPE_CHECKING:
                    from helper import abs
                if TYPE_CHECKING:
                    from helper import x
                if TYPE_CHECKING:
                    from helper import x


                def f() -> int:
                    return abs(-3)


                print(f())
            "},
        ),
        (
            "helper.py",
            "x = 1\n\n\ndef abs(n: int) -> int:\n    return n\n",
        ),
    ]);
    let rebinds = "error[unsupported-syntax] an `if TYPE_CHECKING:` that imports a name bound elsewhere is not supported";
    let mut expected = [3, 5, 7]
        .map(|line| format!("input.py:{line}:4: {rebinds}"))
        .to_vec();
    // The function can read the builtin, since the block never runs.
    expected.push("input.py:12:12: error[possibly-unbound] reading `abs`, which shadows a builtin, in a function that can run before the module binds it is not supported".to_owned());
    assert_eq!(errors.lines().collect::<Vec<_>>(), expected, "{errors}");
}

#[test]
fn rejects_cycles_and_imports_across_files_in_one_report() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import json
                import a
                import helper
            "},
        ),
        ("a.py", indoc! {"
            import b

            X = 1
        "}),
        // The second import of `a` closes the same cycle.
        (
            "b.py",
            indoc! {"
                from a import X
                import a

                print(X, a.X)
            "},
        ),
        (
            "helper.py",
            indoc! {"
                import os
                import input


                def f() -> int:
                    import a
                    return 1
            "},
        ),
    ]), @"
    b.py:1:15: error[import-cycle] import cycle (`a` -> `b` -> `a`) is not supported
    helper.py:1:8: error[unsupported-syntax] importing `os` from outside the source root is not supported yet
    helper.py:2:8: error[unsupported-syntax] importing the entry module is not supported
    input.py:1:8: error[unsupported-syntax] importing `json` from outside the source root is not supported yet
    ");
}

// ty reports an import that rebinds a function as an invalid assignment, but
// accepts a function that rebinds an imported name.
#[test]
fn rejects_functions_that_share_a_name_with_an_import() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                from util import double
                import util as tools


                def double(n: int) -> int:
                    return n + n


                def tools() -> int:
                    return 0


                print(double(2))
            "},
        ),
        (
            "util.py",
            indoc! {"
                def double(n: int) -> int:
                    return n * 2
            "},
        ),
    ]), @"
    input.py:5:5: error[unsupported-syntax] function `double` with the name of an import is not supported
    input.py:9:5: error[unsupported-syntax] function `tools` with the name of an import is not supported
    ");
}

// ty types a module's importers against its stub, so a stub in the source
// root is rejected wherever an import reaches it.
#[test]
fn rejects_first_party_stubs() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import util
                from pkg import core
                import typed.mod

                print(util.double(2), core.STEP, typed.mod.STEP)
            "},
        ),
        (
            "util.py",
            indoc! {"
                def double(n: int) -> int:
                    return n * 2
            "},
        ),
        ("util.pyi", "def double(n: int) -> int: ...\n"),
        ("pkg/__init__.py", ""),
        ("pkg/core.py", "STEP = 1\n"),
        ("pkg/core.pyi", "STEP: int\n"),
        // A package's stub is reached through its submodule.
        ("typed/__init__.py", ""),
        ("typed/__init__.pyi", ""),
        // The package's stub hides its submodules from ty, but the program runs them.
        ("typed/mod.py", indoc! {"
            from . import missing

            STEP = 2
        "}),
    ]), @"
    input.py:1:8: error[unsupported-syntax] importing `util` from a stub file is not supported
    input.py:2:17: error[unsupported-syntax] importing `pkg.core` from a stub file is not supported
    input.py:3:8: error[unsupported-syntax] importing `typed` from a stub file is not supported
    typed/mod.py:1:1: error[unsupported-syntax] importing `typed` from a stub file is not supported
    typed/mod.py:1:15: error[missing-module-member] Module `typed` has no member `missing`
    ");
}

// Each read names one definition, so the report holds only what the gate
// rejects there.
#[test]
fn follows_aliases_to_rejected_definitions() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import relay
                from relay import again

                alias = again


                def call() -> int:
                    return again() + relay.origin.main()


                print(call(), alias(), relay.Base().method(), relay.again())
            "},
        ),
        (
            "relay.py",
            indoc! {"
                import origin
                from origin import Base, main as again
            "},
        ),
        (
            "origin.py",
            indoc! {"
                from collections.abc import Sequence


                def main(argv: Sequence[str] | None = None) -> int:
                    return 1


                class Base:
                    def method(self, argv: Sequence[str] | None = None) -> int:
                        return 1
            "},
        ),
    ]), @"
    origin.py:4:16: error[unsupported-type] `Sequence[str] | None` has type Sequence[str] | None
    origin.py:9:28: error[unsupported-type] `Sequence[str] | None` has type Sequence[str] | None
    ");
}

#[test]
fn rejects_caught_classes_from_outside_the_program() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                from asyncio import QueueEmpty

                from helper import JSONDecodeError

                try:
                    print(1)
                except QueueEmpty:
                    print(2)
                except (ValueError, JSONDecodeError):
                    print(3)


                def f() -> None:
                    from helper import JSONDecodeError

                    try:
                        print(1)
                    except* JSONDecodeError:
                        print(2)
            "},
        ),
        ("helper.py", "from json import JSONDecodeError\n"),
    ]), @"
    helper.py:1:6: error[unsupported-syntax] importing `json` from outside the source root is not supported yet
    input.py:1:21: error[unsupported-syntax] `asyncio.QueueEmpty` is not supported yet
    ");
}

#[test]
fn rejects_reads_of_a_class_that_several_imports_bind() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import sys

                if len(sys.argv) > 5:
                    from first import Failure
                else:
                    from second import Failure

                try:
                    raise Failure()
                except (ValueError, Failure):
                    print(1)
            "},
        ),
        ("first.py", "class Failure(Exception):\n    pass\n"),
        ("second.py", "class Failure(Exception):\n    pass\n"),
    ]), @"
    input.py:9:11: error[unsupported-operation] reading the class `Failure`, which several statements can bind is not supported
    input.py:10:21: error[unsupported-operation] reading the class `Failure`, which several statements can bind is not supported
    ");
}

#[test]
fn lazy_imports_run_on_first_use_only() {
    differential::compare_since(
        "3.15",
        [
            (
                "input.py",
                indoc! {"
                    lazy import m1
                    lazy import m2 as alias
                    lazy from m3 import f, val, Boxed
                    lazy from m4 import g as h
                    lazy import unused1
                    lazy from unused2 import never


                    def arg(label: str) -> int:
                        print('arg', label)
                        return 10


                    def call_in_fn() -> int:
                        return alias.triple(2) + h()


                    print('start')
                    print(m1.add(arg('m1')))
                    print(m1.add(arg('m1-again')))
                    print(f(arg('f')))
                    print(val)
                    print(Boxed(3).n)
                    print(call_in_fn())
                    print(call_in_fn())
                "},
            ),
            (
                "m1.py",
                indoc! {"
                    print('init m1')


                    def add(n: int) -> int:
                        return n + 1
                "},
            ),
            (
                "m2.py",
                indoc! {"
                    print('init m2')


                    def triple(n: int) -> int:
                        return n * 3
                "},
            ),
            (
                "m3.py",
                indoc! {"
                    print('init m3')
                    val: int = 42


                    def f(n: int) -> int:
                        return n + 2


                    class Boxed:
                        def __init__(self, n: int) -> None:
                            self.n = n
                "},
            ),
            (
                "m4.py",
                indoc! {"
                    print('init m4')


                    def g() -> int:
                        return 5
                "},
            ),
            ("unused1.py", "print('init unused1')\n"),
            ("unused2.py", "print('init unused2')\nnever: int = 0\n"),
        ],
    );
}

#[test]
fn lazy_from_resolves_each_name_independently_and_eagerly_when_loaded() {
    differential::compare_since(
        "3.15",
        [
            (
                "input.py",
                indoc! {"
                    lazy from m1 import x, y, bump
                    lazy from consts import ANSWER

                    print('before')
                    print(x)
                    bump()
                    print(x, y)

                    import m2

                    lazy from m2 import z

                    m2.bump()
                    print(z, m2.z)
                    print(ANSWER)
                "},
            ),
            (
                "m1.py",
                indoc! {"
                    print('init m1')
                    x: int = 1
                    y: int = 10


                    def bump() -> None:
                        global x, y
                        x = 2
                        y = 20
                "},
            ),
            (
                "m2.py",
                indoc! {"
                    print('init m2')
                    z: int = 100


                    def bump() -> None:
                        global z
                        z = 200
                "},
            ),
            (
                "consts.py",
                indoc! {"
                    from typing import Final

                    print('init consts')
                    ANSWER: Final = 77
                "},
            ),
        ],
    );
}

#[test]
fn lazy_imports_rebound_before_use_never_run() {
    differential::compare_since(
        "3.15",
        [
            (
                "input.py",
                indoc! {"
                    lazy from m1 import x
                    x = 99
                    print(x)
                "},
            ),
            ("m1.py", "print('init m1')\nx: int = 1\n"),
        ],
    );
}

#[test]
fn lazy_import_errors_propagate_and_retry() {
    differential::compare_since(
        "3.15",
        [
            (
                "input.py",
                indoc! {"
                    lazy import failing
                    lazy from failing2 import val
                    lazy import flaky

                    print('after lazy statements')
                    for i in range(2):
                        try:
                            print(failing.f())
                        except ValueError as e:
                            print('failing', i, e)

                    for i in range(2):
                        try:
                            print(val)
                        except ValueError as e:
                            print('failing2', i, e)

                    for i in range(2):
                        try:
                            print('flaky', i, flaky.ok())
                        except RuntimeError as e:
                            print('flaky err', i, e)
                "},
            ),
            (
                "failing.py",
                indoc! {"
                    print('init failing')
                    if len('a') == 1:
                        raise ValueError('boom1')


                    def f() -> int:
                        return 1
                "},
            ),
            (
                "failing2.py",
                indoc! {"
                    print('init failing2')
                    if len('a') == 1:
                        raise ValueError('boom2')
                    val: int = 1
                "},
            ),
            (
                "state.py",
                indoc! {"
                    attempts: int = 0


                    def next_attempt() -> int:
                        global attempts
                        attempts = attempts + 1
                        return attempts
                "},
            ),
            (
                "flaky.py",
                indoc! {"
                    import state

                    print('init flaky')
                    if state.next_attempt() == 1:
                        raise RuntimeError('first try')


                    def ok() -> int:
                        return 123
                "},
            ),
        ],
    );
}

#[test]
fn lazy_dotted_and_submodule_imports() {
    differential::compare_since(
        "3.15",
        [
            (
                "input.py",
                indoc! {"
                    lazy import pkg1.sub
                    lazy import pkg2.sub as s2
                    lazy from pkg3 import sub1, sub2
                    lazy from pkg4.sub import val4

                    print('before')
                    print(pkg1.x)
                    print('after pkg1.x')
                    print(pkg1.sub.val)
                    print(s2.val)
                    print(sub1.val)
                    print(val4)
                "},
            ),
            ("pkg1/__init__.py", "print('init pkg1')\nx: int = 10\n"),
            ("pkg1/sub.py", "print('init pkg1.sub')\nval: int = 11\n"),
            ("pkg2/__init__.py", "print('init pkg2')\n"),
            ("pkg2/sub.py", "print('init pkg2.sub')\nval: int = 22\n"),
            ("pkg3/__init__.py", "print('init pkg3')\n"),
            ("pkg3/sub1.py", "print('init pkg3.sub1')\nval: int = 31\n"),
            ("pkg3/sub2.py", "print('init pkg3.sub2')\nval: int = 32\n"),
            ("pkg4/__init__.py", "print('init pkg4')\n"),
            ("pkg4/sub.py", "print('init pkg4.sub')\nval4: int = 44\n"),
        ],
    );
}

#[test]
fn lazy_imports_transitive_and_circular() {
    differential::compare_since(
        "3.15",
        [
            (
                "input.py",
                indoc! {"
                    import mid1
                    print('after mid1')
                    print(mid1.f(), mid1.x)

                    from mid2 import f as f2
                    print('after mid2')
                    print(f2())

                    import mid3
                    print('after mid3')
                    lazy from mid3 import f as f3
                    print('after lazy from mid3')
                    print(f3())

                    import cyc_a
                    print('after cyc_a')
                    print(cyc_a.call_b())
                "},
            ),
            (
                "leaf1.py",
                indoc! {"
                    print('init leaf1')
                    x: int = 7


                    def f() -> int:
                        return 1
                "},
            ),
            (
                "mid1.py",
                indoc! {"
                    lazy from leaf1 import f, x
                    print('init mid1')
                "},
            ),
            (
                "leaf2.py",
                indoc! {"
                    print('init leaf2')


                    def f() -> int:
                        return 2
                "},
            ),
            (
                "mid2.py",
                indoc! {"
                    lazy from leaf2 import f
                    print('init mid2')
                "},
            ),
            (
                "leaf3.py",
                indoc! {"
                    print('init leaf3')


                    def f() -> int:
                        return 3
                "},
            ),
            (
                "mid3.py",
                indoc! {"
                    lazy from leaf3 import f
                    print('init mid3')
                "},
            ),
            (
                "cyc_a.py",
                indoc! {"
                    lazy import cyc_b
                    print('init cyc_a')


                    def fa() -> int:
                        return 10


                    def call_b() -> int:
                        return cyc_b.fb()
                "},
            ),
            (
                "cyc_b.py",
                indoc! {"
                    lazy import cyc_a
                    print('init cyc_b')


                    def fb() -> int:
                        return cyc_a.fa() + 5
                "},
            ),
        ],
    );
}

#[test]
fn lazy_imports_stdlib_and_typing() {
    differential::compare_since(
        "3.15",
        indoc! {"
            lazy import math
            lazy from math import sqrt, pi
            lazy from typing import Final, TYPE_CHECKING

            if TYPE_CHECKING:
                lazy from typing import Literal

            X: Final = 4
            print(int(math.sqrt(9)), int(sqrt(16)), pi > 3.0, X)
        "},
    );
}

#[test]
fn lazy_import_in_block_read_by_function() {
    differential::compare_since(
        "3.15",
        [
            (
                "input.py",
                indoc! {"
                    def read_m() -> int:
                        return m.f()


                    def read_x() -> int:
                        return x


                    if len('a') == 2:
                        lazy import m
                        lazy from m import x

                    try:
                        print(read_m())
                    except NameError:
                        print('m unbound')

                    try:
                        print(read_x())
                    except NameError:
                        print('x unbound')

                    if len('a') == 1:
                        lazy import m
                        lazy from m import x

                    print('before call')
                    print(read_m())
                    print(read_x())
                "},
            ),
            (
                "m.py",
                indoc! {"
                    print('init m')
                    x: int = 12


                    def f() -> int:
                        return 34
                "},
            ),
        ],
    );
}
