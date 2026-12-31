use std::fmt::Write;

use indoc::indoc;

use crate::differential::{self, assert_translation};
use crate::support::Program;

#[test]
fn module_global() {
    assert_translation!(indoc! {"
        LIMIT: int | None = None
        ITEMS: list[int] = []


        def limit() -> int:
            if LIMIT is None:
                return -1
            return LIMIT


        def add(n: int) -> None:
            ITEMS.append(n)


        print(limit())
        LIMIT = 5
        add(limit())
        add(2)
        print(ITEMS)
    "});
}

#[test]
fn rejects_call_before_definition() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return g()


        print(f())


        def g() -> int:
            return 99
    "}), @"input.py:2:12: error[possibly-unbound] calling `g` where its definition may not have run is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        items = [0]


        def index() -> int:
            return later()


        items[index()] = 1


        def later() -> int:
            return 0
    "}), @"input.py:5:12: error[possibly-unbound] calling `later` where its definition may not have run is not supported");
    // ty rejects a call at the top level before the def.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(g())


        def g() -> int:
            return 99
    "}), @"
    input.py:1:7: error[unresolved-reference] Name `g` used when not defined
    input.py:1:7: error[dynamic-type] `g()` has type Unknown
    ");
    // An effect between `h` and `g` can run `f` and so `h` before `g`
    // exists, though no effect separates `f` from `h`.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return h()


        def h() -> int:
            return g()


        print(f())


        def g() -> int:
            return 1
    "}), @"input.py:6:12: error[possibly-unbound] calling `g` where its definition may not have run is not supported");
    // A def runs its decorators and defaults, which can call `f` before `g`
    // exists.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return g()


        def deco(fn):
            print(f())
            return fn


        @deco
        def h() -> None:
            pass


        def g() -> int:
            return 1
    "}), @"
    input.py:2:12: error[possibly-unbound] calling `g` where its definition may not have run is not supported
    input.py:5:5: error[missing-annotation] unannotated return for `deco`
    input.py:5:10: error[missing-annotation] unannotated parameter `fn`
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return g()


        BASE = 1
        X = [BASE, f()]


        def g() -> int:
            return 1
    "}), @"input.py:2:12: error[possibly-unbound] calling `g` where its definition may not have run is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return g()


        def h(x: int = f()) -> None:
            pass


        def g() -> int:
            return 1
    "}), @"input.py:2:12: error[possibly-unbound] calling `g` where its definition may not have run is not supported");
    // Before Python 3.14, a def and an annotated assignment evaluate their
    // annotations.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Annotated


        def f() -> int:
            return g()


        def h(x: Annotated[int, f()]) -> int:
            return x


        def g() -> int:
            return 99
    "}), @"input.py:5:12: error[possibly-unbound] calling `g` where its definition may not have run is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Annotated


        def f() -> int:
            return g()


        X: Annotated[int, f()] = 1


        def g() -> int:
            return 99
    "}), @"input.py:5:12: error[possibly-unbound] calling `g` where its definition may not have run is not supported");
}

#[test]
fn forward_call_across_defaults_that_read_names() {
    differential::compare(indoc! {"
        def main() -> int:
            return later() + later([5])


        BASE = [1, 2]
        LIMIT = BASE
        SCALE: int = 3


        def later(xs: list[int] = LIMIT, scale: int = SCALE) -> int:
            return len(xs) * scale


        print(main())
    "});
}

#[test]
fn forward_call_across_a_constant() {
    differential::compare(indoc! {"
        def main() -> None:
            print(helper())


        LIMIT = 3
        SCALE: float = -1.5


        def helper() -> int:
            return LIMIT


        main()
        print(SCALE)
    "});
}

#[test]
fn forward_call_across_a_display() {
    differential::compare(indoc! {"
        def main() -> None:
            print(helper())


        TABLE = [1, 2, (3, 4)]
        NAMES = {'a': [-2, None], 'b': ('x', 1.5)}


        def helper() -> int:
            return 7


        main()
        print(TABLE, NAMES['a'])
    "});
}

#[test]
fn call_after_definition() {
    differential::compare(indoc! {"
        print('starting')


        def f() -> int:
            return g()


        def g() -> int:
            return 99


        print(f())


        def countdown(n: int) -> int:
            if n:
                return countdown(n - 1)
            return f()


        print(countdown(2))
    "});
}

#[test]
fn global_reads_before_assignment_raise() {
    differential::compare_error(indoc! {"
            def later() -> int:
                return LATER


            print(1)
            print(later())
            LATER = 2
        "});
    // Reading a global can raise, so it runs in Python's order.
    differential::compare_error(indoc! {"
            def unset() -> bool:
                return LATER is None


            def side() -> int:
                print('side')
                return 1


            def show() -> None:
                print(LATER, side())


            print(1)
            print(unset())
            LATER = 2
        "});
    differential::compare_error(indoc! {"
            def side() -> int:
                print('side')
                return 1


            def show() -> None:
                print(LATER, side())


            show()
            LATER = 2
        "});
}

// Python looks a global up in the module and then in `builtins`. A
// function reads a global that shares a builtin's name when the module binds
// it before any code that could call the function.
#[test]
fn early_globals_shadow_builtins() {
    differential::compare([
        (
            "input.py",
            indoc! {"
                from helper import abs

                len = 5
                id: int = 7


                def sum(x: int) -> int:
                    return x + 1


                def f() -> int:
                    return len + id + sum(1) + abs(-3)


                print(f())
            "},
        ),
        (
            "helper.py",
            indoc! {"
                def abs(x: int) -> int:
                    return 99
            "},
        ),
    ]);
}

// A function that runs while the module has not bound such a global reads
// the builtin, which the native program cannot.
#[test]
fn rejects_builtin_shadows_that_functions_can_read_unbound() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def no() -> bool:
            return False


        if no():
            len = 5


        def f() -> int:
            return len


        print(f())
    "}), @"input.py:10:12: error[possibly-unbound] reading `len`, which shadows a builtin, in a function that can run before the module binds it is not supported");
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                def no() -> bool:
                    return False


                if no():
                    from helper import abs


                def f() -> int:
                    return abs(-3)


                print(f())
            "},
        ),
        (
            "helper.py",
            indoc! {"
                def abs(x: int) -> int:
                    return 99
            "},
        ),
    ]), @"input.py:10:12: error[possibly-unbound] reading `abs`, which shadows a builtin, in a function that can run before the module binds it is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return len + abs(-3)


        print(f())
        len = 5


        def abs(x: int) -> int:
            return 99
    "}), @"
    input.py:2:12: error[possibly-unbound] reading `len`, which shadows a builtin, in a function that can run before the module binds it is not supported
    input.py:2:18: error[possibly-unbound] reading `abs`, which shadows a builtin, in a function that can run before the module binds it is not supported
    "
    );
    insta::assert_snapshot!(differential::rejected(indoc! {"
        len = 5


        def f() -> int:
            return len


        del len
        print(f())
    "}), @"input.py:8:5: error[unsupported-operation] deleting `len`, which shadows a builtin, is not supported");
}

#[test]
fn final_constant() {
    assert_translation!([
        (
            "input.py",
            indoc! {"
                from typing import Final

                import limits
                from limits import TAG

                STEP: Final = 3
                LOW: Final[int] = -9223372036854775808
                RATE: Final = 2.5
                HUGE: Final = 1e400
                ON: Final = True
                NAME: Final[str] = 'é'
                WIDE: Final[float] = 1
                BIG: Final = 99999999999999999999
                EITHER: Final[int | str] = 5
                LOOSE: Final[object] = 's'


                def either() -> bool:
                    return isinstance(EITHER, int) and EITHER == 5


                def total(n: int) -> int:
                    t = 0
                    for i in range(n):
                        t += STEP
                    return t


                def scaled() -> float:
                    k: Final = 2
                    return RATE * k


                LATE: Final = 7
                print(total(4), LOW, RATE, HUGE, ON, NAME, WIDE, BIG, LATE)
                print(scaled(), WIDE / 2, NAME + TAG, limits.LIMIT, limits.label())
                DERIVED: Final = STEP * 2
                AFTER: Final = 'after'
                print(DERIVED, AFTER)
                print(either(), isinstance(EITHER, str), LOOSE, isinstance(limits.CHOICE, str))
            "},
        ),
        (
            "limits.py",
            indoc! {"
                from typing import Final

                LIMIT: Final = 10
                TAG: Final = '!'
                CHOICE: Final[int | str] = 'c'


                def label() -> str:
                    return TAG + TAG
            "},
        ),
    ]);
}

#[test]
fn final_names_bound_after_their_readers_stay_module_state() {
    // A `Final` name bound after code that reads it stays module state.
    differential::compare_error(indoc! {"
            from typing import Final


            def later() -> int:
                return LATER


            print(later())
            LATER: Final = 2
        "});
}

// The entry imports `left` and `right`, which both import `config`, so
// `config` runs once, first.
#[test]
fn diamond() {
    differential::compare(Program::fixture("diamond", "input.py"));
}

#[test]
fn package() {
    differential::compare(Program::fixture("package", "input.py"));
}

// A `bool` that reaches an `int` parameter from another module, by an
// alias or through the module, keeps its kind.
#[test]
fn imported_bool_arguments() {
    differential::compare([
        (
            "input.py",
            indoc! {"
                import shapes
                from shapes import show as display
                from shapes import twice

                print(display(True), shapes.twice(False), twice(4))
            "},
        ),
        (
            "shapes.py",
            indoc! {r#"
                def show(x: int) -> str:
                    return f"{x!r} {x + 1}"


                def twice(n: int) -> str:
                    return f"{n!r} {n * 2}"
            "#},
        ),
    ]);
}

#[test]
fn final_module_binding_overrides_a_conditional_import() {
    differential::compare([
        (
            "input.py",
            indoc! {"
                from facade import value as result
                print(result())
            "},
        ),
        (
            "facade.py",
            indoc! {"
                def flag() -> bool:
                    return True

                if flag():
                    from other import value
                from helper import value
            "},
        ),
        (
            "helper.py",
            indoc! {"
                def value() -> int:
                    return 1
            "},
        ),
        (
            "other.py",
            indoc! {"
                def value() -> int:
                    return 2
            "},
        ),
    ]);
}

#[test]
fn rejects_a_module_level_getattr() {
    insta::assert_snapshot!(differential::rejected(Program::from([
        ("input.py", "import aliased, ann, assign, branch, fromimp, gl, lam, loops, plain\n\n\ndef __getattr__(name: str) -> int:\n    return 0\n"),
        ("plain.py", "def __getattr__(name: str) -> int:\n    return 1\n"),
        ("branch.py", "flag = [1]\nif flag:\n    def __getattr__(name: str) -> int:\n        return 2\n"),
        ("assign.py", "def f(name: str) -> int:\n    return 3\n\n\n__getattr__ = f\n"),
        ("lam.py", "__getattr__ = lambda name: 4\n"),
        ("fromimp.py", "from plain import __getattr__\n"),
        ("aliased.py", "import plain as __getattr__\n"),
        ("loops.py", "for __getattr__ in range(2):\n    pass\n"),
        ("gl.py", "def set_it() -> None:\n    global __getattr__\n    __getattr__ = lambda name: 5\n"),
        ("lib2.py", "def __getattr__(name: str) -> int:\n    return 6\n"),
        ("ann.py", "from typing import Annotated\nimport lib2\n\nX: Annotated[int, lib2.nope] = 1\nprint(X)\n"),
    ])), @"
    aliased.py:1:8: error[unsupported-syntax] a module-level `__getattr__` is not supported
    assign.py:5:1: error[unsupported-syntax] a module-level `__getattr__` is not supported
    branch.py:3:9: error[unsupported-syntax] a module-level `__getattr__` is not supported
    fromimp.py:1:19: error[unsupported-syntax] a module-level `__getattr__` is not supported
    gl.py:2:12: warning[unresolved-global] Invalid global declaration of `__getattr__`: `__getattr__` has no declarations or bindings in the global scope
    gl.py:3:5: error[unsupported-syntax] a module-level `__getattr__` is not supported
    gl.py:3:26: error[dynamic-type] `name` has type Unknown
    input.py:4:5: error[unsupported-syntax] a module-level `__getattr__` is not supported
    lam.py:1:1: error[unsupported-syntax] a module-level `__getattr__` is not supported
    lam.py:1:22: error[dynamic-type] `name` has type Unknown
    lib2.py:1:5: error[unsupported-syntax] a module-level `__getattr__` is not supported
    loops.py:1:5: error[unsupported-syntax] a module-level `__getattr__` is not supported
    plain.py:1:5: error[unsupported-syntax] a module-level `__getattr__` is not supported
    ");
}

#[test]
fn getattr_names_that_are_not_module_attributes_stay_accepted() {
    differential::compare(indoc! {"
        if False:
            def __getattr__(name: str) -> int:
                return 10


        def g() -> int:
            __getattr__ = 5
            return __getattr__


        def h(__getattr__: int) -> int:
            return __getattr__


        comp = [__getattr__ for __getattr__ in range(2)]
        print(g(), h(1), comp)
    "});
}

#[test]
fn classes_of_another_module_read_as_values() {
    differential::compare([
        (
            "input.py",
            "import mod_a\nprint(mod_a.AppError == mod_a.AppError)\nprint(mod_a.AppError)\n",
        ),
        ("mod_a.py", "class AppError(Exception): pass\n"),
    ]);
}

#[test]
fn rejects_a_name_that_only_a_type_checking_block_binds() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {r#"
                import lib

                try:
                    value = lib.Imported()
                    print("built", value is not None)
                except AttributeError:
                    print("no attribute")
            "#},
        ),
        (
            "lib.py",
            indoc! {r"
                from typing import TYPE_CHECKING

                if TYPE_CHECKING:
                    from other import Imported
            "},
        ),
        ("other.py", "class Imported: pass\n"),
    ]), @"
    input.py:4:13: error[unsupported-operation] calling `Imported`, which is not a function is not supported
    input.py:4:13: error[unsupported-operation] reading `Imported`, which is not a function is not supported
    ");
}

#[test]
fn a_module_that_an_expression_computes_is_rejected() {
    insta::assert_snapshot!(differential::rejected([
        (
            "main.py",
            indoc! {"
                import sys

                import tools

                print((tools if tools.ready() else tools).LIMIT)
                print(list(map((tools if tools.ready() else tools).double, [1])))
                print((sys if tools.ready() else sys).maxsize)
                (tools if tools.ready() else tools).sys.exit(1)
            "},
        ),
        (
            "tools.py",
            indoc! {"
                import sys

                LIMIT = 3


                def ready() -> bool:
                    print('ready')
                    return True


                def double(x: int) -> int:
                    return x * 2
            "},
        ),
    ]), @"
    main.py:5:7: error[unsupported-syntax] an attribute of a module that an expression computes is not supported
    main.py:6:16: error[unsupported-syntax] an attribute of a module that an expression computes is not supported
    main.py:7:7: error[unsupported-syntax] an attribute of a module that an expression computes is not supported
    main.py:8:1: error[unsupported-syntax] an attribute of a module that an expression computes is not supported
    ");
}

#[test]
fn a_cycle_lacks_a_module_until_its_import_runs() {
    differential::compare([
        ("main.py", "import first\n\nfirst.late()\n"),
        (
            "first.py",
            indoc! {"
                import second

                second.go()
                import tools


                def late() -> None:
                    second.go()
            "},
        ),
        (
            "second.py",
            indoc! {r#"
                def go() -> None:
                    try:
                        from first import tools

                        print(tools.LIMIT)
                    except ImportError:
                        print("no tools")
            "#},
        ),
        ("tools.py", "print(\"tools run\")\nLIMIT = 3\n"),
    ]);
}

#[test]
fn a_submodule_imports_a_module_from_its_package_after_the_package_does() {
    differential::compare([
        (
            "main.py",
            "import pkg\nimport pkg.child\n\npkg.child.go()\n",
        ),
        (
            "pkg/__init__.py",
            "import pkg.child as child\n\nchild.go()\nimport sys\n",
        ),
        (
            "pkg/child.py",
            indoc! {r#"
                def go() -> None:
                    try:
                        from . import sys

                        print(sys.maxsize)
                    except ImportError:
                        print("missing")
            "#},
        ),
    ]);
}

#[test]
fn a_module_that_only_a_type_checking_block_imports_is_missing() {
    differential::compare([
        (
            "main.py",
            indoc! {r#"
                try:
                    from bridge import sys

                    print(sys.maxsize)
                except ImportError:
                    print("no sys")
            "#},
        ),
        (
            "bridge.py",
            indoc! {"
                from typing import TYPE_CHECKING

                if TYPE_CHECKING:
                    import sys
            "},
        ),
    ]);
}

#[test]
fn a_cycle_that_binds_a_name_to_two_modules_is_rejected() {
    let program = |read: &str| {
        differential::rejected([
            ("main.py", "import first\n"),
            (
                "first.py",
                "import second\nimport old as tools\nsecond.go()\nimport new as tools\n",
            ),
            ("second.py", &format!("def go() -> None:\n    {read}\n")),
            ("old.py", "LIMIT = 1\n"),
            ("new.py", "LIMIT = 2\n"),
        ])
    };
    insta::assert_snapshot!(program("from first import tools; print(tools.LIMIT)"), @"second.py:2:23: error[unsupported-operation] reading the module `tools`, which `first` binds more than once is not supported");
    insta::assert_snapshot!(program("import first; print(first.tools.LIMIT)"), @"second.py:2:25: error[unsupported-operation] reading the module `tools`, which `first` binds more than once is not supported");
}

#[test]
fn a_module_that_imports_another_twice_passes_it_on() {
    differential::compare([
        (
            "main.py",
            "from bridge import tools\n\nprint(tools.LIMIT)\n",
        ),
        (
            "bridge.py",
            indoc! {"
                def flag() -> bool:
                    return False


                import tools

                if flag():
                    import tools
            "},
        ),
        ("tools.py", "LIMIT = 3\n"),
    ]);
}

#[test]
fn a_cycle_passes_on_a_module_that_it_already_imported() {
    differential::compare([
        ("main.py", "import first\n"),
        ("first.py", "import sys\nimport tools\nimport second\n"),
        (
            "second.py",
            "from first import sys, tools\n\nprint(sys.maxsize, tools.LIMIT)\n",
        ),
        ("tools.py", "LIMIT = 3\n"),
    ]);
}

#[test]
fn a_cycle_that_imports_two_functions_as_one_name_is_rejected() {
    let program = |read: &str| {
        differential::rejected([
            ("main.py", "import first\n"),
            (
                "first.py",
                "import second\nfrom sys import exit as action\nsecond.go()\nfrom builtins import input as action\n",
            ),
            ("second.py", &format!("def go() -> None:\n    {read}\n")),
        ])
    };
    insta::assert_snapshot!(program("import first; first.action(7)"), @"second.py:2:19: error[unsupported-operation] calling `action`, which `first` binds in a block is not supported");
    insta::assert_snapshot!(program("from first import action; action(7)"), @"second.py:2:23: error[unsupported-operation] importing `action`, which `first` binds in a block is not supported");
}

#[test]
fn modules_hold_many_variables() {
    let names: Vec<_> = (0..300).map(|index| format!("v{index}")).collect();
    let mut program = names.join(" = [1]\n") + " = [1]\n";
    let values = names.join(", ");
    writeln!(
        program,
        "\n\ndef total() -> int:\n    return len([{values}])\n\n\nprint(total())"
    )
    .unwrap();
    differential::compare(&program);
}
