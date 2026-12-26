// A function that reads a module-level name before the module binds it
// raises `NameError`, and CPython's traceback adds a "Did you mean" hint
// from the names the raising frame can see. These programs bind every
// name they suggest before the error, so the hint holds on every release.

use indoc::indoc;

use crate::differential;

#[test]
fn suggests_builtins() {
    differential::compare_messages(indoc! {"
        def f() -> int:
            return lenn


        print(f())
        lenn = 1
    "});
}

// 3.11 and 3.12 stop at the first of the locals, the globals and the
// builtins that has a match, and later releases take the closest of all.
#[test]
fn searches_locals_then_globals_then_builtins() {
    differential::compare_messages(indoc! {"
        def f(lennox: int) -> int:
            return lenn + lennox


        lens = 0
        print(f(1))
        lenn = 1
    "});
}

// A global that functions read is module state, so the hint checks whether
// the module has bound it yet.
#[test]
fn suggests_module_state_once_bound() {
    differential::compare_messages(indoc! {"
        def lens() -> int:
            return totl


        def show() -> int:
            return totals + lenn


        totl = 1
        print(lens(), show())
        lenn = 1
        totals = 2
    "});
    differential::compare_messages(indoc! {"
        def f() -> int:
            return lenn + lens


        print(f())
        lens = 1
        lenn = 1
    "});
}

// Before printing an uncaught error, 3.13 and later remove `__file__` from
// `__main__`, 3.14 replaces `__annotations__` with `__annotate__`, and 3.15
// no longer sets `__cached__`.
#[test]
fn suggests_the_attributes_the_import_system_sets() {
    differential::compare_messages(indoc! {"
        def f() -> int:
            return __fil__


        print(f())
        __fil__ = 1
    "});
    differential::compare_messages([
        ("input.py", "import helper\n"),
        (
            "helper.py",
            indoc! {"
                def f() -> int:
                    return __fil__


                print(f())
                __fil__ = 1
            "},
        ),
    ]);
    for name in ["__cache__", "__annotation__"] {
        let helper =
            format!("def f() -> int:\n    return {name}\n\n\nprint(f())\n{name}: int = 1\n");
        differential::compare_messages([
            ("input.py", "import helper\n"),
            ("helper.py", helper.as_str()),
        ]);
    }
}

// 3.11 and 3.12 leave out the locals that nested functions read.
#[test]
fn suggests_captured_locals() {
    differential::compare_messages(indoc! {"
        def f() -> int:
            countr = 1

            def g() -> int:
                return countr

            print(g())
            return counter


        print(f())
        counter = 1
    "});
}

// A comprehension runs in its own frame on 3.11 and in its function's
// frame later, where the parameter comes first.
#[test]
fn searches_the_frame_that_runs_the_read() {
    differential::compare_messages(indoc! {"
        def f(items: list[int]) -> list[int]:
            return [itemz for item in items]


        print(f([1]))
        itemz = 2
    "});
}

#[test]
fn suggests_imported_locals() {
    differential::compare_messages([
        (
            "input.py",
            indoc! {"
                def f() -> int:
                    import helper

                    print(helper.value)
                    return helperr


                print(f())
                helperr = 1
            "},
        ),
        ("helper.py", "value = 1\n"),
    ]);
}

// 3.12 inlines the comprehension, and from 3.13 its variables are gone by
// the time the traceback prints.
#[test]
fn suggests_comprehension_variables_only_while_they_live() {
    for program in [
        indoc! {"
            def f(xs: list[int]) -> list[int]:
                return [abcq for abcd in xs]


            print(f([1]))
            abcq = 1
        "},
        indoc! {"
            def f(xs: list[int]) -> int:
                y = [abcd for abcd in xs]
                print(y)
                return abcq


            print(f([1]))
            abcq = 1
        "},
    ] {
        differential::compare_messages(program);
    }
}

#[test]
fn suggests_attributes_of_self() {
    differential::compare_messages(indoc! {"
        def f(self: list[int]) -> int:
            return append


        print(f([]))
        append = 1
    "});
}

#[test]
fn suggests_standard_library_imports() {
    differential::compare_messages(indoc! {"
        def f() -> int:
            return sys


        print(f())
        sys = 1
    "});
}

// 3.15 also spells a suggestion outside ASCII with escapes.
#[test]
fn escapes_suggestions_outside_ascii() {
    differential::compare_messages(indoc! {"
        def f() -> int:
            café = 1
            return cafe + café


        print(f())
        cafe = 1
    "});
}
