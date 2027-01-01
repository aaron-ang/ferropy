use indoc::{formatdoc, indoc};

use crate::{
    differential::{self, assert_translation},
    support::{Program, RELEASES},
};

#[test]
fn raises_built_in_exceptions() {
    for exception in [
        "ValueError",
        "ValueError()",
        r#"ValueError("text")"#,
        r#"KeyError("key")"#,
        "KeyError(5)",
        "LookupError(True)",
        "ArithmeticError(2.5)",
        "RuntimeError(1 + 2j)",
        "Exception(None)",
        r#"IOError("disk")"#,
        "EnvironmentError",
        "MemoryError",
        "GeneratorExit",
        "StopIteration",
        r#"StopIteration("text")"#,
    ] {
        differential::compare_error(&format!("raise {exception}\n"));
    }
}

#[test]
fn raises_and_catches_every_exception_class() {
    differential::compare(Program::fixture("exhaustive", "exceptions.py"));
}

#[test]
fn raises_and_catches_the_exception_classes_of_later_releases() {
    for (release, class, base) in [
        ("3.13", "PythonFinalizationError", "RuntimeError"),
        ("3.15", "ImportCycleError", "ImportError"),
    ] {
        differential::compare_since(
            release,
            &formatdoc! {"
                for text in ['a', 'b']:
                    try:
                        if text == 'a':
                            raise {class}(text)
                        raise {base}(text)
                    except {class} as error:
                        print(repr(error), error, isinstance(error, {base}))
                    except {base} as error:
                        print(repr(error), error, isinstance(error, {class}))
            "},
        );
    }
}

#[test]
fn system_exit_sets_the_status() {
    for argument in [
        "",
        "()",
        "(0)",
        "(3)",
        "(-1)",
        "(True)",
        "(None)",
        r#"("")"#,
        r#"("bye")"#,
    ] {
        differential::compare_exit(&format!("print(1)\nraise SystemExit{argument}\n"));
    }
}

#[test]
fn raises_from_functions_and_branches() {
    differential::compare_error(indoc! {r#"
        def check(n: int, limit: int | None) -> int:
            if limit is None:
                raise ValueError("no limit")
            elif n > limit:
                raise ValueError(f"{n} is more than {limit}")
            else:
                size = "small"
            print(size)
            while True:
                if n > 1:
                    return n
                n += 1

        def find(names: list[str], name: str) -> int:
            for i in range(len(names)):
                if names[i] == name:
                    return i
            raise KeyError(name)

        def never(x: int) -> None:
            raise NotImplementedError

        print(check(1, 5))
        print(find(["a", "b"], "b"))
        total = 0
        if total:
            raise RuntimeError("unreachable")
        else:
            label = "ok"
        print(label)
        print(check(7, 5))
        never(1)
    "#});
}

#[test]
fn functions_that_never_return() {
    differential::compare_error([
        (
            "main.py",
            indoc! {r#"
                from typing import NoReturn

                import errors
                from errors import fail

                def stop(code: int) -> NoReturn:
                    if code:
                        fail(f"code {code}")
                    raise SystemExit

                def spin(n: int) -> NoReturn:
                    while True:
                        if n > 2:
                            errors.fail("spun")
                        n += 1

                def pick(n: int) -> int:
                    if n < 3:
                        return n
                    fail("too big")

                def absolute(n: int) -> str:
                    if n > 0:
                        sign = "+"
                    else:
                        stop(n)
                    return sign

                print(pick(1), absolute(4))
                if pick(2) > 5:
                    spin(1)
                print(absolute(-1))
            "#},
        ),
        (
            "errors.py",
            indoc! {"
                from typing import NoReturn

                def fail(message: str) -> NoReturn:
                    raise ValueError(message)
            "},
        ),
    ]);
}

#[test]
fn makes_the_exception_before_its_cause() {
    let program = |raise: &str| {
        let text = indoc! {r#"
            def text(name: str) -> str:
                print(name)
                return name

            def zero() -> int:
                print("zero")
                return 0

        "#};
        format!("{text}raise {raise}\n")
    };
    for raise in [
        r#"ValueError(text("raised")) from KeyError(text("cause"))"#,
        r#"ValueError(text("raised")) from KeyError"#,
        r#"ValueError(text("raised")) from None"#,
        r#"KeyError(text("raised")) from ValueError(1 // zero())"#,
        r#"KeyError(1 // zero()) from ValueError(text("cause"))"#,
    ] {
        differential::compare_error(&program(raise));
    }
}

#[test]
fn an_import_propagates_the_exception() {
    differential::compare_error([
        ("main.py", "print(1)\nimport broken\nprint(2)\n"),
        (
            "broken.py",
            "x = 1\nprint(x)\nif x:\n    raise ImportError(\"broken\")\n",
        ),
    ]);
}

#[test]
fn raise_translation() {
    assert_translation!(indoc! {r#"
        def check(n: int) -> int:
            if n < 0:
                raise ValueError(f"negative: {n}") from None
            return n

        print(check(1))
    "#});
}

#[test]
fn rejects_what_raise_cannot_translate() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import NoReturn

        def make() -> ValueError:
            return ValueError()

        def stop() -> NoReturn:
            raise ValueError

        def fail(kind: int, items: list[int]) -> None:
            if kind == 0:
                raise make()
            if kind == 1:
                raise ValueError("a", 1)
            if kind == 2:
                raise ValueError(items)
            if kind == 3:
                raise ImportError("a", name="b")
            if kind == 4:
                raise ValueError(*items)
            if kind == 5:
                raise StopIteration
            if kind == 6:
                raise KeyboardInterrupt
            if kind == 7:
                print(ExceptionGroup("a", [ValueError()]).split(lambda error: True))
            if kind == 8:
                raise UnicodeDecodeError
            if kind == 9:
                raise ValueError from make()
            if kind == 10:
                print(stop())
            raise
    "#}), @"
    input.py:17:32: error[unsupported-syntax] keyword argument of a built-in exception is not supported yet
    input.py:23:15: error[unsupported-syntax] raising `KeyboardInterrupt` is not supported
    input.py:25:57: error[unsupported-syntax] `split` with a function is not supported yet
    input.py:27:15: error[unsupported-syntax] raising `UnicodeDecodeError` is not supported yet
    input.py:31:15: error[unsupported-type] `stop()` has type Never
    input.py:32:5: error[unsupported-syntax] `raise` without an exception outside an `except` clause is not supported yet
    ");
}

#[test]
fn rejects_names_of_a_module_that_always_raises() {
    insta::assert_snapshot!(differential::rejected([
        (
            "main.py",
            "import broken\nfrom broken import x\nprint(broken.x + x)\n",
        ),
        (
            "broken.py",
            indoc! {"
                x = 1
                def show() -> None:
                    print(x)
                show()
                raise ImportError
            "},
        ),
    ]), @"
    main.py:2:20: error[unsupported-type] `x` has type Never
    main.py:3:7: error[unsupported-type] `broken.x` has type Never
    main.py:3:18: error[unsupported-type] `x` has type Never
    ");
}

#[test]
fn unreachable_statements_still_end_their_block() {
    differential::compare(indoc! {r#"
        from typing import Literal, NoReturn

        def fail(n: int) -> NoReturn:
            raise ValueError(n)

        def kind(x: int | str) -> int:
            if isinstance(x, int):
                return 1
            elif isinstance(x, str):
                return 2
            raise AssertionError("no")

        def color(c: Literal["r", "g"]) -> int:
            if c == "r":
                return 1
            if c == "g":
                return 2
            fail(3)

        def first(n: int) -> int:
            for i in [1, 2]:
                if n > i:
                    fail(i)
                return i
            return n

        def nested(x: int | str, n: int) -> str:
            if n > 0:
                text = "a"
            else:
                if isinstance(x, int):
                    return "i"
                elif isinstance(x, str):
                    return "s"
                raise AssertionError
            return text

        print(kind(1), kind("a"), color("g"), first(0), nested(1, 0), nested("b", 0), nested(1, 1))
    "#});
}

#[test]
fn passes_a_function_that_never_returns() {
    differential::compare_error(indoc! {"
        from typing import Callable, NoReturn

        def fail(x: int) -> NoReturn:
            print(x)
            raise ValueError(x)

        def apply(f: Callable[[int], int], n: int) -> int:
            if n == 0:
                return 0
            return f(n)

        print(apply(fail, 0))
        print(apply(fail, 1))
    "});
}

#[test]
fn a_name_deleted_before_a_call_that_never_returns_stays_bound() {
    differential::compare_error(indoc! {r#"
        from typing import NoReturn

        def fail() -> NoReturn:
            raise ValueError

        def count(n: int) -> None:
            text = "a"
            while n < 3:
                n += 1
                if n == 3:
                    del text
                    fail()
                print(text)

        count(0)
    "#});
}

#[test]
fn assertions() {
    differential::compare(indoc! {r#"
        def note(text: str) -> str:
            print("message", text)
            return text

        def check(n: int, limit: int) -> int:
            assert n > 0
            assert n < limit, note(f"{n} is not below {limit}")
            return n * 2

        def attempt(n: int) -> None:
            try:
                print(check(n, 5))
                assert n > 1, [n]
            except AssertionError as error:
                print("failed", error)

        attempt(1)
        attempt(0)
        attempt(9)

        def width(x: int | str | None) -> int:
            assert x is not None, "missing"
            assert isinstance(x, (int, str)), f"unexpected {x}"
            if isinstance(x, int):
                return x
            assert len(x) > 0 and x[0] == "a", 3
            return len(x)

        def constant(size: tuple[int, str]) -> str:
            name = "limit"
            assert name, f"empty {name}"
            assert size, f"empty {size[0]}"
            assert (y := 5), y
            return f"{name} {size[1]} {y}"

        print(constant((1, "a")))

        for value in [4, "abc", "b", None]:
            try:
                print(width(value))
            except AssertionError as error:
                print("failed", error)

        def bound(kind: int) -> str:
            if kind == 0:
                name = "zero"
            elif kind == 1:
                name = "one"
            else:
                assert 0, f"kind {kind}"
            return name

        def always(kind: int) -> str:
            while kind > 0:
                name = "loop"
                if kind == 3:
                    return name
                del name
                assert False
            assert True, "never"
            return "end"

        print(bound(0), bound(1), always(0), always(3))
        for kind in [2, 5]:
            try:
                print(bound(kind), always(1))
            except AssertionError as error:
                print("failed", error)

        def named(text: str) -> int:
            assert (n := len(text)) > 2, f"{n} is short"
            assert (m := n - 3) and text, m
            return n + m

        for text in ["ab", "abc", "abcd"]:
            try:
                print(named(text))
            except AssertionError as error:
                print("failed", error)
            finally:
                print("done")
    "#});
}

#[test]
fn uncaught_assertions() {
    for assertion in [
        "assert 0",
        "assert len('') == 1, 'text'",
        "assert False, None",
        "assert [], 1.5",
        "assert 1 // 0, 'text'",
        "assert False, 1 // 0",
    ] {
        differential::compare_error(&format!("print(1)\n{assertion}\nprint(2)\n"));
    }
}

#[test]
fn assertions_rebind_deleted_names() {
    differential::compare(indoc! {"
        def last(items: list[int]) -> int:
            name = size = 0
            for item in items:
                del name, size
                assert (name := item) > 0 and (size := item * 2) > 2
            return name + size

        print(last([]), last([2, 3]))
        try:
            print(last([2, 1]))
        except AssertionError:
            print('small')
    "});
}

#[test]
fn rejects_unbound_names_around_assertion_messages() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def last(items: list[int]) -> str:
            name = 'a'
            for item in items:
                del name
                assert item > 0, (name := 'm')
            return name
    "}), @"
    input.py:4:13: error[possibly-unbound] deleting `name` before every path assigns it is not supported
    input.py:6:12: error[possibly-unbound] reading `name` before every path assigns it is not supported
    ");
}

#[test]
fn creates_the_programs_own_exceptions() {
    differential::compare_error(include_str!("../fixtures/exception_classes.py"));
}

// Earlier releases find other methods, which `docs/differences.md` describes.
#[test]
fn finds_the_methods_of_several_built_in_bases() {
    differential::compare_since("3.14", include_str!("../fixtures/exception_bases.py"));
}

#[test]
fn binds_the_programs_own_exceptions() {
    differential::compare(include_str!("../fixtures/exception_names.py"));
}

#[test]
fn clauses_reuse_the_name_of_an_exception() {
    differential::compare(include_str!("../fixtures/exception_clauses.py"));
}

#[test]
fn frees_the_programs_own_exceptions() {
    differential::compare(include_str!("../fixtures/exception_finalizers.py"));
}

#[test]
fn exceptions_hold_functions() {
    differential::compare(include_str!("../fixtures/exception_functions.py"));
}

#[test]
fn exceptions_hold_bytes() {
    differential::compare(indoc! {r#"
        class Bad(ValueError):
            def __init__(self, data: bytes, at: int) -> None:
                super().__init__(data, at)
                self.data = data
                self.at = at

        class Raw(Exception):
            data = b"none"

        def check(data: bytes) -> str:
            if b"\xff" in data:
                raise Bad(data, data.find(b"\xff"))
            return data.decode()

        for data in [b"abc", b"a\xffb", b"\xc3", b"ok\x80\x81"]:
            try:
                print(check(data))
            except Bad as error:
                print(error, repr(error), error.args, error.data[error.at])
            except UnicodeDecodeError as error:
                print(error.args[:4] == ("utf-8", data, len(data) - 1, len(data)), len(error.args))
        try:
            raise Raw(b"x")
        except Raw as error:
            print(error, error.data, error.args)
            error.data = b"new"
            print(error.data)
        try:
            raise KeyError(b"k") from ValueError(b"v", 1)
        except KeyError as error:
            print(error, repr(error.__cause__))
    "#});
}

#[test]
fn the_errors_of_text_encodings_have_five_arguments() {
    differential::compare(indoc! {r#"
        for data in [b"\xff", b"zz\xc3", b"\xe2\x82"]:
            try:
                print(data.decode())
            except UnicodeDecodeError as error:
                print(error.args[:4], len(error.args), isinstance(error, ValueError))
                error.args = (1,)
                print(error.args)
        for text in ["\xe9", "a\xe9\xdf"]:
            try:
                print(text.encode("ascii"))
            except UnicodeError as error:
                print(error.args[:4], len(error.args))
    "#});
}

#[test]
fn reports_an_uncaught_exception_of_the_program() {
    let errors = indoc! {"
        class Plain(Exception):
            pass

        class Coded(Plain, ValueError):
            def __init__(self, code: int) -> None:
                self.code = code

        class Missing(KeyError):
            pass

        class Empty(Exception):
            def __init__(self) -> None:
                self.args = ()
    "};
    for raise in [
        "Plain",
        "Plain()",
        r#"Plain("text")"#,
        r#"Plain("text", 2)"#,
        "Plain(Plain(1))",
        "Coded(4)",
        r#"Missing("key")"#,
        "Empty",
        "Plain(1) from Coded(2)",
    ] {
        differential::compare_report(&format!("{errors}\nraise {raise}\n"));
        differential::compare_report([
            ("errors.py", errors),
            (
                "main.py",
                &format!("import errors\nfrom errors import *\n\nraise {raise}\n"),
            ),
        ]);
    }
}

// typeshed gives `code` the type `str | int | None`, but `SystemExit` accepts
// any object, so ty takes code that handles another type to be unreachable.
#[test]
fn rejects_exit_codes_that_ty_does_not_expect() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Quit(SystemExit):
            pass

        class Stop(SystemExit):
            def __init__(self, status: int | float) -> None:
                super().__init__(status)

        class Base(Exception):
            def __init__(self, data: bytes) -> None:
                super().__init__(data)

        class Mixin:
            def __init__(self, *status: float) -> None:
                super().__init__(*status)

        class Both(Base, SystemExit):
            pass

        class Mixed(Mixin, SystemExit):
            pass

        def leave(kind: int, given: list[int | None]) -> None:
            if kind == 0:
                raise SystemExit(given[0])
            if kind == 1:
                raise SystemExit(b"text")
            if kind == 2:
                raise Quit(2.5)
            if kind == 3:
                raise SystemExit("text", 2)
            raise Quit(*given)
    "#}), @"
    input.py:6:26: error[unsupported-syntax] creating `Stop` with a code that is not an `int`, a `str` or `None` is not supported
    input.py:10:26: error[unsupported-syntax] creating `Base` with a code that is not an `int`, a `str` or `None` is not supported
    input.py:14:26: error[unsupported-syntax] creating `Mixin` with several arguments is not supported yet
    input.py:26:26: error[unsupported-syntax] creating `SystemExit` with a code that is not an `int`, a `str` or `None` is not supported
    input.py:28:20: error[unsupported-syntax] creating `Quit` with a code that is not an `int`, a `str` or `None` is not supported
    input.py:30:34: error[unsupported-syntax] creating `SystemExit` with several arguments is not supported yet
    input.py:31:16: error[unsupported-syntax] creating `Quit` with several arguments is not supported yet
    ");
}

#[test]
fn exceptions_convert_to_text_with_their_own_methods() {
    differential::compare(include_str!("../fixtures/exception_text.py"));
}

#[test]
fn an_uncaught_exception_prints_its_own_text() {
    differential::compare_error(indoc! {r#"
        class Shown(Exception):
            def __str__(self) -> str:
                print("asked")
                return "shown"

        raise Shown("kept")
    "#});
    differential::compare_error(indoc! {r#"
        class Broken(Exception):
            def __str__(self) -> str:
                raise ValueError("inside")

        raise Broken("kept")
    "#});
}

#[test]
fn rejects_exception_classes_it_cannot_translate() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        class Stop(StopIteration):
            pass

        class Interrupt(KeyboardInterrupt):
            pass

        class Decode(UnicodeDecodeError):
            pass

        class Bound(Exception):
            args = (1,)

        class Code(SystemExit):
            code = 4

        class Conflict(OSError, SystemExit):
            pass
    "}), @"
    input.py:4:17: error[unsupported-syntax] class that inherits from `KeyboardInterrupt` is not supported
    input.py:7:14: error[unsupported-syntax] class that inherits from `UnicodeDecodeError` is not supported yet
    input.py:11:5: error[unsupported-syntax] binding `args`, which a built-in exception defines, in a class body is not supported yet
    input.py:14:5: error[unsupported-syntax] binding `code`, which a built-in exception defines, in a class body is not supported yet
    input.py:16:7: error[instance-layout-conflict] Class will raise `TypeError` at runtime due to incompatible bases: Bases `OSError` and `SystemExit` cannot be combined in multiple inheritance
    ");
}

#[test]
fn rejects_code_that_names_recursion_error() {
    insta::assert_snapshot!(differential::rejected([
        ("input.py", indoc! {r#"
            import builtins
            from builtins import RecursionError as Imported
            from typing import cast

            import other

            Alias = RecursionError


            class Deep(RecursionError):
                pass


            def handles(n: int) -> int:
                try:
                    return handles(n + 1)
                except (ValueError, RecursionError):
                    return n


            def raises() -> None:
                raise RecursionError("deep")


            def raises_class() -> None:
                raise Alias


            def through_modules(error: Exception) -> bool:
                try:
                    raises()
                except builtins.RecursionError:
                    pass
                except Imported:
                    pass
                except other.Renamed:
                    pass
                return isinstance(error, RecursionError)


            def matches(error: Exception) -> int:
                match error:
                    case RecursionError():
                        return 1
                return 0


            def annotated(error: RecursionError) -> None:
                print(error)


            def quoted(error: "RecursionError", errors: "list[RecursionError]") -> None:
                print(len(errors))


            def container() -> int:
                return len(list[RecursionError]())


            def converted(error: Exception) -> None:
                cast(RecursionError, error)


            type Declared = RecursionError


            def catches_the_base(error: "RuntimeError") -> int:
                try:
                    return 1
                except RuntimeError:
                    return 0
                except Exception:
                    return 2
        "#}),
        ("other.py", "Renamed = RecursionError\n"),
    ]), @"
    input.py:2:22: error[unsupported-syntax] `builtins.RecursionError` is not supported yet
    input.py:7:9: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:10:12: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:17:25: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:22:11: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:26:11: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:32:12: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:32:12: error[unsupported-syntax] `builtins.RecursionError` is not supported yet
    input.py:34:12: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:36:12: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:38:30: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:43:14: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:48:22: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:49:11: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:52:20: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:52:51: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:57:16: error[unsupported-type] `list[RecursionError]` is an alias object of a class, which is not a value yet
    input.py:57:21: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    input.py:61:10: error[unsupported-type] `RecursionError` has type TypeForm[RecursionError]
    input.py:64:17: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    other.py:1:11: error[unsupported-syntax] `RecursionError`, which native code does not raise for a deep recursion, is not supported
    ");
}

#[test]
fn rejects_uses_of_exceptions_it_cannot_translate() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Disk(OSError):
            pass

        class Needs(Exception):
            def __init__(self, x: int) -> None:
                self.x = x

        def use(error: Exception, disk: Disk) -> None:
            print(disk.errno, error.__context__, error.__traceback__)
            error.add_note("note")
            error.with_traceback(None)
            print(error.args[0])
            del error.args
            ValueError.__init__(error, 1)

        class Mixin:
            pass

        def mix(error: Exception, mixin: Mixin) -> None:
            if isinstance(error, Mixin):
                print(error)
            if isinstance(mixin, Exception):
                raise mixin

        def fail(kind: int, items: list[int]) -> None:
            if kind == 0:
                raise Disk(1, "text")
            if kind == 1:
                raise Disk(*items)
            if kind == 2:
                raise Needs
            if kind == 3:
                raise ValueError(ValueError)
    "#}), @"
    input.py:9:11: error[unsupported-syntax] attribute `errno` of a built-in exception is not supported yet
    input.py:9:23: error[unsupported-syntax] attribute `__context__` of a built-in exception is not supported yet
    input.py:9:42: error[unsupported-syntax] attribute `__traceback__` of a built-in exception is not supported yet
    input.py:10:5: error[unsupported-syntax] attribute `add_note` of a built-in exception is not supported yet
    input.py:11:5: error[unsupported-syntax] attribute `with_traceback` of a built-in exception is not supported yet
    input.py:13:9: error[unsupported-syntax] attribute `args` of a built-in exception is not supported yet
    input.py:14:5: error[unsupported-syntax] `__init__` of a built-in exception called on another object is not supported
    input.py:21:15: error[unsupported-type] `error` has type Exception & Mixin
    input.py:23:15: error[unsupported-type] `mixin` has type Mixin & Exception
    input.py:27:23: error[unsupported-syntax] creating `Disk` with several arguments is not supported yet
    input.py:29:20: error[unsupported-syntax] creating `Disk` with several arguments is not supported yet
    input.py:31:15: error[unsupported-syntax] raising `Needs` without the arguments that it needs is not supported
    ");
}

#[test]
fn exception_groups_have_attributes_and_methods() {
    differential::compare(indoc! {r#"
        def main() -> None:
            g = ExceptionGroup("g", [ValueError(1), ExceptionGroup("n", [TypeError(2)])])
            print(g.message, g.exceptions, len(g.exceptions), g.args, str(g), repr(g), g.__cause__)
            for error in g.exceptions:
                print(isinstance(error, ExceptionGroup))
            matched, rest = g.split(ValueError)
            print(matched, rest)
            part = g.subgroup((ValueError, TypeError))
            print(part)
            other = g.derive([OSError("x")])
            print(other.message)
            try:
                raise g
            except ExceptionGroup as e:
                print("caught", e.message)

        main()
    "#});
}

#[test]
fn split_takes_classes_of_the_program_and_nested_groups() {
    differential::compare(indoc! {r#"
        class Code(Exception):
            pass

        def main() -> None:
            n = ExceptionGroup("n", [ValueError("a"), ExceptionGroup("m", [TypeError("b"), KeyError("k")])])
            m, r = n.split(TypeError)
            print(m, r)
            for error in n.exceptions:
                if isinstance(error, ExceptionGroup):
                    print(error.message, len(error.exceptions))
            c = Code("c")
            g = ExceptionGroup("g", [c, ValueError("v")])
            x, y = g.split(Code)
            print(x, y, isinstance(x, ExceptionGroup))
            if x is not None:
                print(x.exceptions[0] is c)

        main()
    "#});
}

// A group class matches the whole group, although ty takes the members of what
// it matches for groups.
#[test]
fn rejects_splitting_a_group_by_group_classes() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def main(group: ExceptionGroup[Exception]) -> None:
            print(group.split(ExceptionGroup))
            print(group.subgroup((ValueError, ExceptionGroup)))

        main(ExceptionGroup("g", [ValueError("a")]))
    "#}), @"
    input.py:2:23: error[unsupported-syntax] `split` with `ExceptionGroup` is not supported
    input.py:3:39: error[unsupported-syntax] `subgroup` with `ExceptionGroup` is not supported
    ");
}

#[test]
fn rejects_derive_with_a_value_ty_rejects_once() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def main(group: ExceptionGroup[ValueError]) -> None:
            print(group.derive(5))
            print(group.derive(["a"]))

        main(ExceptionGroup("g", [ValueError("a")]))
    "#}), @"
    input.py:2:11: error[no-matching-overload] No overload of bound method `BaseExceptionGroup.derive` matches arguments
    input.py:3:11: error[no-matching-overload] No overload of bound method `BaseExceptionGroup.derive` matches arguments
    ");
}

#[test]
fn split_copies_the_cause_and_derive_does_not() {
    differential::compare(indoc! {r#"
        def main() -> None:
            group = ExceptionGroup("k", [ValueError("x")])
            group.__cause__ = ValueError("cause")
            matched, rest = group.split(ValueError)
            if matched is not None:
                print(matched.__cause__, rest)
            derived = group.derive([OSError("x")])
            print(derived.__cause__)

        main()
    "#});
}

#[test]
fn narrows_base_exception_group_and_its_members() {
    differential::compare(indoc! {r#"
        def main() -> None:
            base = BaseExceptionGroup("b", [ValueError("v")])
            print(base.message, base.exceptions)
            for error in base.exceptions:
                print(isinstance(error, BaseException))

        main()
    "#});
}

#[test]
fn groups_raise_and_catch() {
    differential::compare(indoc! {r#"
        def make(n: int) -> ExceptionGroup:
            return ExceptionGroup("made", [ValueError(n)])

        def main() -> None:
            try:
                raise make(2)
            except ExceptionGroup as e:
                print("first", e.message, e.exceptions)
            try:
                raise ExceptionGroup("direct", [KeyError("k")]) from ValueError("c")
            except BaseExceptionGroup as e:
                print("second", e.message, isinstance(e, ExceptionGroup))
                print(e.__cause__)
            try:
                try:
                    raise ExceptionGroup("inner", [TypeError("t")])
                except ExceptionGroup as inner:
                    raise inner
            except BaseExceptionGroup as outer:
                print("third", outer.message)
            try:
                try:
                    raise ValueError("w")
                except ValueError as v:
                    raise ExceptionGroup("wrapped", [v]) from v
            except ExceptionGroup as wrapped:
                print("fourth", wrapped.message, wrapped.__cause__)

        main()
    "#});
}

#[test]
fn groups_in_lists_and_text() {
    differential::compare(indoc! {r#"
        def main() -> None:
            items: list[ExceptionGroup] = []
            g = ExceptionGroup("g", [ValueError(1)])
            items.append(g)
            print(f"{g}", f"{g!r}", items)
            print(g)

        main()
    "#});
}

#[test]
fn creating_groups_checks_the_arguments() {
    differential::compare(indoc! {r#"
        def main() -> None:
            try:
                ExceptionGroup("g", [])
            except ValueError:
                print("empty")
            try:
                ExceptionGroup("g", [ValueError(), 3])  # type: ignore
            except ValueError:
                print("not an exception")
            try:
                ExceptionGroup("g", [SystemExit(1)])  # type: ignore
            except TypeError:
                print("not an Exception")
            try:
                ExceptionGroup("g", ValueError())  # type: ignore
            except TypeError:
                print("not a sequence")

        main()
    "#});
}

#[test]
fn augmented_args_evaluate_the_exception_once_before_the_right_side() {
    differential::compare(include_str!("../fixtures/exception_augmented_args.py"));
}

#[test]
fn groups_hold_exceptions_with_their_own_text_and_equality() {
    differential::compare(include_str!("../fixtures/exception_groups.py"));
}

// Earlier releases show other arguments, which `docs/differences.md` describes.
#[test]
fn the_repr_of_a_group_ends_its_cycles_as_cpython_does() {
    differential::compare_since("3.13", include_str!("../fixtures/exception_group_repr.py"));
}

#[test]
fn an_uncaught_group_prints_the_text_that_its_exceptions_define() {
    for python in RELEASES {
        differential::native_stderr(
            indoc! {r#"
                class Fails(Exception):
                    def __str__(self) -> str:
                        raise KeyError("str")

                class Shown(Exception):
                    def __str__(self) -> str:
                        return f"shown {self.args}"

                class Empty(Exception):
                    def __str__(self) -> str:
                        return ""

                raise ExceptionGroup("u", [Shown(1), Empty(2), ExceptionGroup("n", [Fails()])])
            "#},
            python,
            indoc! {"
                ExceptionGroup: u (3 sub-exceptions)
                  Shown: shown (1,)
                  Empty
                  ExceptionGroup: n (1 sub-exception)
                    Fails: <exception str() failed>
            "},
        );
    }
}

#[test]
fn uncaught_group_prints_its_nested_exceptions() {
    for python in RELEASES {
        differential::native_stderr(
            indoc! {r#"
                def main() -> None:
                    print("start")
                    raise ExceptionGroup("outer", [ValueError("a"), ExceptionGroup("inner", [TypeError("b"), KeyError("k")])])

                main()
            "#},
            python,
            indoc! {"
                ExceptionGroup: outer (2 sub-exceptions)
                  ValueError: a
                  ExceptionGroup: inner (2 sub-exceptions)
                    TypeError: b
                    KeyError: 'k'
            "},
        );
    }
}

#[test]
fn union_exceptions_are_caught_and_reraised() {
    differential::compare(indoc! {r#"
        class Made(Exception):
            def __init__(self, code: int) -> None:
                super().__init__(f"made {code}")
                self.code = code


        class Other(ValueError):
            pass


        def fail(kind: int) -> None:
            if kind == 0:
                raise Made(4)
            raise Other("other")


        def relay(kind: int) -> int:
            try:
                fail(kind)
            except (Made, Other) as error:
                print("relay", error, error.args)
                raise error
            return 0


        def rethrow(kind: int) -> None:
            try:
                fail(kind)
            except (Made, Other):
                print("again")
                raise


        def main() -> None:
            for kind in range(2):
                try:
                    relay(kind)
                except Made as error:
                    print("made", error.code)
                except Other as error:
                    print("other", error)
            try:
                rethrow(0)
            except Exception as error:
                print("outer", error)
            try:
                relay(0)
            except (Made, Other) as error:
                print("code", error.args)


        main()
    "#});
}

#[test]
fn union_exception_attributes_and_methods() {
    differential::compare(indoc! {r#"
        class E1(Exception):
            def __init__(self, c: int) -> None:
                super().__init__(c); self.code = c
            def m(self, k: int = 1) -> int: return k
        class E2(Exception):
            def __init__(self, c: str) -> None:
                super().__init__(c); self.code = c
            def m(self, k: int = 2) -> str: return "m" + str(k)
        def g(i: int) -> None:
            try:
                if i: raise E1(3)
                raise E2("x")
            except (E1, E2) as e:
                print(e.code, e.m(), e.m(k=4), e.args, str(e), repr(e))
                raise
        for i in (0, 1):
            try: g(i)
            except Exception as e: print("out", e)
        def h(e: E1 | E2) -> None:
            raise e
        try: h(E1(1))
        except E1 as e: print(e.code)
        "#});
}

#[test]
fn union_exception_attributes_are_assigned() {
    differential::compare(indoc! {r#"
        class A(Exception): pass
        class B(Exception): pass
        class C(Exception):
            def __init__(self, code: int) -> None:
                self.code = code
        class E(SystemExit): pass
        def f(e: A | B, cause: A | B | None) -> None:
            e.args = (1, "two")
            print(e.args, str(e))
            e.__cause__ = cause
            print(repr(e.__cause__), e.__cause__ is cause)
        def g(e: C | E) -> None:
            print(e.code)
            e.code = 5
            print(e.code)
        def mk(first: bool) -> A | B:
            print("mk")
            return A("a") if first else B("b")
        f(A(), B("cause"))
        f(B("b"), None)
        g(C(1))
        g(E(2))
        mk(False).args = ("x",)
        print(mk(True).args)
    "#});
}

#[test]
fn exception_group_subclasses_basic_and_errors() {
    differential::compare(indoc! {r#"
        class PlainEG(ExceptionGroup):
            pass

        class TypedEG(ExceptionGroup[ValueError]):
            pass

        class PlainBEG(BaseExceptionGroup):
            pass

        def main() -> None:
            g = PlainEG("boom", [ValueError("a"), TypeError("b")])
            print(
                isinstance(g, PlainEG),
                isinstance(g, ExceptionGroup),
                isinstance(g, BaseExceptionGroup),
                isinstance(g, Exception),
            )
            print(g.message, g.exceptions, g.args, str(g), repr(g))

            matched, rest = g.split(ValueError)
            print(type(matched), matched, type(rest), rest)
            sub = g.subgroup(TypeError)
            print(type(sub), sub)
            d = g.derive([KeyError("k")])
            print(type(d), isinstance(d, PlainEG), isinstance(d, ExceptionGroup), d)

            tg = TypedEG("typed", [ValueError("v")])
            print(isinstance(tg, ExceptionGroup), isinstance(tg, Exception), tg.message, repr(tg))

            bg = PlainBEG("base", [ValueError("v")])
            print(
                isinstance(bg, PlainBEG),
                isinstance(bg, BaseExceptionGroup),
                isinstance(bg, ExceptionGroup),
                isinstance(bg, Exception),
                repr(bg),
            )
            bg2 = PlainBEG("sys", [SystemExit(1)])
            print(bg2.message, bg2.exceptions)

            cls: type[PlainEG] = PlainEG
            made = cls("via-cls", [ValueError("c")])
            print(isinstance(made, PlainEG), made.message, made.exceptions)

            try:
                PlainEG("empty", [])
            except ValueError:
                print("eg rejects empty")

            try:
                raise g
            except Exception as caught:
                print("caught as Exception:", isinstance(caught, PlainEG), caught)

        main()
    "#});
}

#[test]
fn exception_group_subclasses_override_init_and_derive() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterable

        class TaggedEG(ExceptionGroup):
            def __init__(
                self,
                msg: str,
                excs: list[Exception],
            ) -> None:
                super().__init__(msg, excs)
                self.code = 0

            def derive(self, excs: Iterable[Exception]) -> "TaggedEG":
                out = TaggedEG(self.message, list(excs))
                out.code = self.code
                return out

        class ChildTaggedEG(TaggedEG):
            pass

        class SuperDeriveEG(ExceptionGroup):
            def derive(self, excs: Iterable[Exception]) -> ExceptionGroup:
                return super().derive(list(excs))

        def describe(g: TaggedEG | SuperDeriveEG) -> None:
            print(g.message, len(g.exceptions), g.subgroup(ValueError))

        def main() -> None:
            g = TaggedEG("outer", [ValueError("v1"), TypeError("t1")])
            g.code = 7
            print(g.code, g.message, g.exceptions, g.args, repr(g))

            matched, rest = g.split(ValueError)
            print(
                isinstance(matched, TaggedEG),
                isinstance(rest, TaggedEG),
                matched,
                rest,
            )
            if isinstance(matched, TaggedEG):
                print("matched code:", matched.code)
            if isinstance(rest, TaggedEG):
                print("rest code:", rest.code)

            sub = g.subgroup(TypeError)
            if isinstance(sub, TaggedEG):
                print("sub code:", sub.code, sub.exceptions)

            inner = TaggedEG("inner", [ValueError("v2"), KeyError("k")])
            inner.code = 9
            outer = TaggedEG("nest", [ValueError("v"), inner])
            outer.code = 5
            try:
                try:
                    raise outer
                except* ValueError as eg:
                    print("caught*:", isinstance(eg, TaggedEG), eg.message, eg.exceptions)
                    if isinstance(eg, TaggedEG):
                        print("caught* code:", eg.code)
            except TaggedEG as rem:
                print("remaining:", rem.code, rem.message, rem.exceptions)

            c = ChildTaggedEG("child", [ValueError("cv"), TypeError("ct")])
            c.code = 11
            csub = c.subgroup(ValueError)
            print("child sub:", isinstance(csub, TaggedEG), csub)

            s = SuperDeriveEG("sup", [ValueError("sv"), TypeError("st")])
            ssub = s.subgroup(ValueError)
            print("super derive:", type(ssub), ssub)

            describe(g)
            describe(s)

        main()
    "#});
}

#[test]
fn uncaught_exception_group_subclass_prints_nested_exceptions() {
    for python in RELEASES {
        differential::native_stderr(
            indoc! {r#"
                class MyEG(ExceptionGroup):
                    pass

                raise MyEG("top", [ValueError("one"), MyEG("sub", [KeyError("k")])])
            "#},
            python,
            indoc! {"
                MyEG: top (2 sub-exceptions)
                  ValueError: one
                  MyEG: sub (1 sub-exception)
                    KeyError: 'k'
            "},
        );
    }
}

#[test]
fn rejects_invalid_group_subclass_uses() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class MyEG(ExceptionGroup):
            pass

        class StaticDerive(ExceptionGroup):
            @staticmethod
            def derive(excs: list[Exception]) -> ExceptionGroup:
                return ExceptionGroup("m", excs)

        class ArityDerive(ExceptionGroup):
            def derive(self) -> ExceptionGroup:
                return ExceptionGroup("m", [ValueError()])

        def f(g: MyEG) -> None:
            try:
                raise g
            except* MyEG:
                pass
            g.split(MyEG)
            g.subgroup(MyEG)
    "#}), @"
    input.py:6:9: error[unsupported-syntax] binding `derive`, which a built-in exception defines, to something other than a method is not supported
    input.py:6:9: error[incompatible-method-override] Invalid override of method `derive`: Definition is incompatible with `BaseExceptionGroup.derive`
    input.py:10:9: error[unsupported-syntax] `derive` with parameters other than `self` and the exceptions is not supported
    input.py:10:9: error[incompatible-method-override] Invalid override of method `derive`: Definition is incompatible with `BaseExceptionGroup.derive`
    input.py:16:13: error[unsupported-syntax] `except*` clause that catches `MyEG` is not supported
    input.py:18:13: error[unsupported-syntax] `split` with `MyEG` is not supported
    input.py:19:16: error[unsupported-syntax] `subgroup` with `MyEG` is not supported
    ");
}
