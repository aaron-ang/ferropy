use indoc::indoc;

use crate::{
    differential::{self, assert_translation},
    support::RELEASES,
};

#[test]
fn runs_every_clause() {
    differential::compare(include_str!("../fixtures/try_clauses.py"));
}

#[test]
fn binds_names_on_every_path() {
    differential::compare(include_str!("../fixtures/try_names.py"));
}

#[test]
fn nests_clauses_loops_and_scopes() {
    differential::compare(include_str!("../fixtures/try_nesting.py"));
}

#[test]
fn narrows_names_after_an_early_exit() {
    differential::compare(include_str!("../fixtures/try_narrowing.py"));
}

#[test]
fn except_star_clauses_run_and_bind_names() {
    differential::compare(include_str!("../fixtures/except_star.py"));
}

#[test]
fn except_star_clauses_bind_names_on_every_path() {
    differential::compare(include_str!("../fixtures/except_star_names.py"));
}

#[test]
fn an_exception_no_clause_catches_ends_the_program() {
    differential::compare_error(indoc! {r#"
        def check(items: list[int]) -> int:
            try:
                return items[3]
            except (KeyError, ValueError) as error:
                print(error)
                return 0
            finally:
                print("finally")

        print(check([1]))
    "#});
    differential::compare_error(indoc! {r#"
        try:
            raise KeyError("first")
        except KeyError as error:
            raise ValueError(f"second {error}") from error
        finally:
            raise TypeError("third")
    "#});
    differential::compare_exit(indoc! {r#"
        try:
            print("try")
        except BaseException:
            print("not caught")
        else:
            raise SystemExit("bye")
        finally:
            print("finally")
    "#});
}

#[test]
fn an_import_can_fail_in_a_try_clause() {
    differential::compare([
        (
            "app.py",
            indoc! {r#"
                try:
                    import broken
                except ValueError as error:
                    print("import", error)
                try:
                    import broken
                except ValueError as error:
                    print("again", error)
            "#},
        ),
        (
            "broken.py",
            indoc! {r#"
                print("broken")
                raise ValueError("broken")
            "#},
        ),
    ]);
}

#[test]
fn a_clause_unbinds_an_attribute_of_its_module() {
    differential::compare([
        (
            "app.py",
            indoc! {r#"
                import broken

                try:
                    print(broken.name)
                except AttributeError:
                    print("no attribute")
                try:
                    print(broken.other)
                except AttributeError:
                    print("no attribute")
            "#},
        ),
        (
            "broken.py",
            indoc! {r#"
                def identity(n: int) -> int:
                    return n

                name = 1
                try:
                    if identity(name) == 1:
                        raise ValueError("text")
                except ValueError as name:
                    print(name)
                other = 1
                for number in range(3):
                    try:
                        if identity(number) == 1:
                            raise ValueError("other")
                    except ValueError as other:
                        other = 2
                        break
            "#},
        ),
    ]);
}

#[test]
fn an_exception_keeps_the_elements_added_before_it() {
    differential::compare(indoc! {r"
        def inverse(n: int) -> int:
            return 6 // (3 - n)

        unique = {1}
        try:
            unique.update(inverse(n) for n in range(5))
        except ZeroDivisionError:
            print(sorted(unique))
    "});
}

#[test]
fn try_translation() {
    assert_translation!(indoc! {"
        def first(items: list[int]) -> int:
            for item in items:
                try:
                    if item > 2:
                        break
                    return 10 // item
                except ZeroDivisionError:
                    continue
                finally:
                    print(item)
            return 0

        print(first([0, 1]))
    "});
}

#[test]
fn rejects_what_try_cannot_translate() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Subgroup(ExceptionGroup[ValueError]):
            pass

        def fail(kind: int, classes: type[ValueError]) -> str:
            try:
                raise ValueError(kind)
            except StopIteration:
                pass
            except KeyboardInterrupt:
                pass
            except (UnicodeTranslateError, KeyError):
                pass
            except classes:
                pass
            except ValueError:
                pass
            return ""

        fail(1, ValueError)
    "#}), @"
    input.py:1:16: error[unsupported-syntax] class that inherits from `ExceptionGroup` is not supported yet
    input.py:4:30: error[unsupported-type] `type[ValueError]` has type type[ValueError]
    input.py:7:12: error[unsupported-syntax] matching an exception with `StopIteration` is not supported yet
    input.py:9:12: error[unsupported-syntax] matching an exception with `KeyboardInterrupt` is not supported
    input.py:11:13: error[unsupported-syntax] matching an exception with `UnicodeTranslateError` is not supported yet
    input.py:13:12: error[unsupported-syntax] matching an exception with a value other than the name of a class is not supported yet
    ");
}

#[test]
fn rejects_a_bare_except_before_another_clause() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        def fail(kind: int) -> int:
            try:
                if kind:
                    raise ValueError(kind)
                return kind
            except:
                return 0
            except ValueError:
                return 1

        print(fail(1))
    "}), @"
    input.py:6:5: error[unsupported-syntax] a bare `except:` clause before another clause is not supported
    ");
}

#[test]
fn rejects_jumps_out_of_an_except_star_clause() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def leaves() -> int:
            for i in range(3):
                try:
                    raise ExceptionGroup("g", [ValueError(i)])
                except* ValueError:
                    if i == 1:
                        break
                    continue
            return 0

        def returns() -> int:
            try:
                raise ExceptionGroup("g", [ValueError(1)])
            except* ValueError:
                return 1
            return 0

        print(leaves(), returns())
    "#}), @"
    input.py:7:17: error[unsupported-syntax] `break` in an `except*` clause is not supported
    input.py:8:13: error[unsupported-syntax] `continue` in an `except*` clause is not supported
    input.py:15:9: error[unsupported-syntax] `return` in an `except*` clause is not supported
    ");
}

#[test]
fn except_star_clauses_run_jumps_of_loops_and_functions_they_contain() {
    differential::compare(indoc! {r#"
        def loops() -> int:
            result = 0
            try:
                raise ExceptionGroup("g", [ValueError(1)])
            except* ValueError:
                total = 0
                for i in range(5):
                    if i == 3:
                        break
                    total += i
                    continue
                def inner() -> int:
                    return total
                result = inner()
            return result

        print(loops())
    "#});
}

#[test]
fn rejects_what_except_star_cannot_translate() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def groups() -> None:
            try:
                raise ExceptionGroup("g", [ValueError(1)])
            except* ExceptionGroup:
                pass
            except* (ValueError, BaseExceptionGroup):
                pass

        def deletes(name: str) -> None:
            try:
                raise ExceptionGroup("g", [ValueError(1), TypeError(2)])
            except* ValueError:
                del name
            except* TypeError:
                print(name)

        def unbinds() -> None:
            e: Exception = KeyError(1)
            try:
                raise ExceptionGroup("g", [ValueError(1), TypeError(2)])
            except* ValueError as e:
                print(e)
            except* TypeError:
                print(e)

        groups()
        deletes("a")
        unbinds()
    "#}), @"
    input.py:4:13: error[unsupported-syntax] `except*` clause that catches `ExceptionGroup` is not supported
    input.py:6:26: error[unsupported-syntax] `except*` clause that catches `BaseExceptionGroup` is not supported
    input.py:15:15: error[possibly-unbound] reading `name` before every path assigns it is not supported
    input.py:24:15: error[possibly-unbound] reading `e` before every path assigns it is not supported
    ");
}

#[test]
fn except_star_clauses_read_what_they_store() {
    differential::compare(indoc! {r#"
        def main(log: list[str]) -> None:
            try:
                raise ExceptionGroup("g", [ValueError(1), TypeError(2)])
            except* ValueError as group:
                text = "value"
                log.append(text)
                for error in group.exceptions:
                    log.append(repr(error))
            except* TypeError as group:
                text = "type"
                if group.message:
                    first, second = text, 1
                    log.append(first * second)
                for error in group.exceptions:
                    log.append(repr(error))
            print(log)

        main([])
    "#});
}

#[test]
fn rejects_reads_that_an_earlier_except_star_clause_changes() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def flags(count: int) -> None:
            flag = False
            try:
                raise ExceptionGroup("g", [ValueError(1), TypeError(2)])
            except* ValueError:
                flag = True
            except* TypeError:
                if flag:
                    print("both")
                print(flag)
                count += 1

        def narrows(text: str | None) -> None:
            if text is None:
                return
            try:
                raise ExceptionGroup("g", [ValueError(1), TypeError(2)])
            except* ValueError:
                text = None
            except* TypeError:
                print(len(text))

        def loops(words: list[str]) -> None:
            value: str | int | None = None
            try:
                raise ExceptionGroup("g", [ValueError(1), TypeError(2)])
            except* ValueError:
                value = 1
            except* TypeError:
                for value in words:
                    print(value + "!")
                if value:
                    print("some")

        flags(1)
        narrows("a")
        loops(["a"])
    "#}), @"
    input.py:8:12: error[unsupported-syntax] reading `flag` where an earlier `except*` clause can leave another type is not supported yet
    input.py:21:19: error[unsupported-syntax] reading `text` where an earlier `except*` clause can leave another type is not supported yet
    input.py:32:12: error[unsupported-syntax] reading `value` where an earlier `except*` clause can leave another type is not supported yet
    ");
}

// ty narrows one operand by the literal type of the other.
#[test]
fn rejects_comparisons_with_a_type_that_ignores_an_early_exit() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def finishes(want: bool, count: int) -> None:
            done = False
            try:
                print(1 // count)
                done = True
            finally:
                if want == done:
                    print("yes" if want else "no")
                print(done < count)

        finishes(True, 1)
    "#}), @"input.py:7:20: error[unsupported-syntax] reading `done` where a `try` statement that ends early can leave another type is not supported yet");
}

#[test]
fn clauses_change_the_items_of_a_dict() {
    differential::compare(indoc! {r#"
        def main(counts: dict[str, int], count: int) -> None:
            try:
                counts["a"] += 1
                print(1 // count)
                counts["a"] += 1
            finally:
                counts["a"] += 10
                print(counts["a"])

        main({"a": 0}, 1)
        try:
            main({"a": 0}, 0)
        except ZeroDivisionError:
            print("zero")
    "#});
}

#[test]
fn a_rejected_handler_keeps_earlier_rejections() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        import json

        def clause() -> None:
            lines = [json.dumps(1)]
            try:
                print("a")
            except json.JSONDecodeError:
                lines.append("b")
            lines.append("c")

        def named() -> None:
            error = json.dumps(1)
            try:
                print("a")
            except json.JSONDecodeError as error:
                print("b")
            print(error)
    "#}), @"
    input.py:1:8: error[unsupported-syntax] importing `json` from outside the source root is not supported yet
    input.py:7:12: error[unsupported-syntax] matching an exception with a value other than the name of a class is not supported yet
    input.py:15:12: error[unsupported-syntax] matching an exception with a value other than the name of a class is not supported yet
    ");
}

#[test]
fn rejects_raising_again_outside_a_handler() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def fail() -> None:
            raise

        try:
            raise ValueError
        except ValueError:
            fail()

            def again() -> None:
                raise
        finally:
            raise
    "}), @"
    input.py:2:5: error[unsupported-syntax] `raise` without an exception outside an `except` clause is not supported yet
    input.py:10:9: error[unsupported-syntax] `raise` without an exception outside an `except` clause is not supported yet
    input.py:12:5: error[unsupported-syntax] `raise` without an exception outside an `except` clause is not supported yet
    ");
}

#[test]
fn rejects_names_that_a_clause_may_not_bind() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def names(kind: int) -> None:
            kept = 1
            try:
                if kind:
                    raise ValueError("a")
                value = 1
                del kept
                print(kind)
            except ValueError as error:
                print(value, kept)
            else:
                print(value)
            finally:
                print(value)
            print(value, error)

        names(1)
    "#}), @"
    input.py:10:15: error[possibly-unbound] reading `value` before every path assigns it is not supported
    input.py:14:15: error[possibly-unbound] reading `value` before every path assigns it is not supported
    input.py:15:18: error[unresolved-reference] Name `error` used when not defined
    ");
}

#[test]
fn finally_reads_what_the_try_statement_cannot_change() {
    differential::compare(indoc! {r#"
        def after(n: int | None) -> int:
            if n is None:
                return 0
            try:
                return n
            finally:
                print(n + 1)


        print(after(1), after(None))


        def tested(n: int | str | None, k: int) -> int:
            if n is None:
                return 0
            try:
                if isinstance(n, int):
                    return n // k
                return len(n)
            except ZeroDivisionError:
                return -1
            finally:
                print(n)


        print(tested(1, 1), tested(1, 0), tested("ab", 1), tested(None, 1))


        def caught(n: int | None) -> int:
            if n is None:
                return 0
            try:
                half = n // 0
                return half
            except ZeroDivisionError:
                return n + 2
            finally:
                print(n + 1)


        print(caught(3))
    "#});
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def narrowed(n: int | str) -> None:
            if n == "":
                return
            try:
                if not isinstance(n, int):
                    raise ValueError
                print(n)
            finally:
                print(n + 1)


        narrowed(1)
    "#}), @"input.py:9:15: error[unsupported-syntax] reading `n` where a `try` statement that ends early can leave another type is not supported yet");
}

#[test]
fn finally_reads_what_a_called_function_rebinds() {
    differential::compare(indoc! {r#"
        def outer(n: int, label: str | None) -> int:
            def change() -> None:
                nonlocal n, label
                n += 1
                label = None

            try:
                change()
                return n
            finally:
                print(n + 1, label)


        print(outer(1, "a"))
        count = 1
        name: str | None = "a"


        def change() -> None:
            global count, name
            count += 1
            name = None


        def uses() -> int:
            try:
                change()
                return count
            finally:
                print(count + 1, name)


        print(uses())
        try:
            change()
        finally:
            print(count, name)
    "#});
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def outer(n: int | None) -> int:
            if n is None:
                return 0

            def reset() -> None:
                nonlocal n
                n = None

            try:
                reset()
                return 1
            finally:
                print(n)
                print(n + 1)


        count: int | None = 1


        def reset() -> None:
            global count
            count = None


        def uses() -> int:
            if count is None:
                return 0
            try:
                reset()
                return 1
            finally:
                print(count + 1)


        print(outer(1), uses())
        if count is not None:
            try:
                reset()
            finally:
                print(count + 1)
    "}), @"
    input.py:14:15: error[unsupported-union] `n` has union type int | None where it needs one type
    input.py:14:15: error[unsupported-operator] Operator `+` is not supported between objects of type `int | None` and `Literal[1]`
    input.py:32:15: error[unsupported-syntax] narrowing `count`, which a function can rebind, instead of a local variable is not supported
    input.py:40:15: error[unsupported-syntax] narrowing `count`, which a function can rebind, instead of a local variable is not supported
    ");
}

#[test]
fn finally_reads_containers_that_change_in_place() {
    differential::compare(indoc! {r#"
        def changes(k: int) -> None:
            s: set[int] = {1}
            d: dict[str, int] = {}
            xs = [1]
            try:
                s |= {k}
                d["a"] = k
                xs *= 2
                xs += [1 // k]
            except ZeroDivisionError:
                print("zero", len(xs))
            finally:
                print(sorted(s), d, len(xs))


        changes(1)
        changes(0)
    "#});
}

#[test]
fn rejects_reads_whose_type_ignores_an_early_exit() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def returns(value: str | None) -> None:
            done = False
            try:
                if value is not None:
                    return
                value = None
                done = True
            finally:
                if done:
                    print(value)

        def repeats() -> None:
            shown: str | None = None
            for index in range(3):
                if shown is None:
                    print(index)
                try:
                    if index:
                        break
                    continue
                finally:
                    shown = "x"
            print(shown is None)

        def formats(value: int, spec: str) -> None:
            state: str | None = None
            try:
                state = "set"
                shown = f"{value:{spec}}"
                state = None
                print(shown)
            except ValueError:
                print(state is None)

        returns("a")
        repeats()
        formats(1, "z")
    "#}), @"
    input.py:9:12: error[unsupported-syntax] reading `done` where a `try` statement that ends early can leave another type is not supported yet
    input.py:10:19: error[unsupported-syntax] reading `value` where a `try` statement that ends early can leave another type is not supported yet
    input.py:15:12: error[unsupported-syntax] reading `shown` where a `try` statement that ends early can leave another type is not supported yet
    input.py:23:11: error[unsupported-syntax] reading `shown` where a `try` statement that ends early can leave another type is not supported yet
    input.py:33:15: error[unsupported-syntax] reading `state` where a `try` statement that ends early can leave another type is not supported yet
    ");
}

#[test]
fn rejects_reads_after_a_jump_from_a_later_clause() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def alias(value: str | None) -> None:
            absent = value is None
            try:
                if absent:
                    return
            finally:
                print(value)

        def cleans(count: int) -> None:
            state: str | None = None
            while True:
                try:
                    print(1 // count)
                    state = "a"
                finally:
                    break
            print(state is None)

        def handles(spec: str) -> None:
            state: str | None = None
            for index in range(2):
                print(state is None)
                try:
                    print(1 // 1)
                    state = "a"
                    shown = f"{index:{spec}}"
                    state = None
                    print(shown)
                except ValueError:
                    if index == 0:
                        continue
                    break
            print(state is None)

        def deletes(count: int) -> None:
            name = "a"
            for index in range(2):
                try:
                    del name
                    print(index // count)
                    name = "b"
                finally:
                    break
            print(name)

        def pair(value: int) -> tuple[int | None, str]:
            return (value if value > 0 else None, "t")

        def holds() -> None:
            both = pair(1)
            if both[0] is None:
                return
            for _ in range(2):
                print(both[0] is None)
                try:
                    continue
                finally:
                    both = pair(0)

        def indexes(both: tuple[int | None, str], count: int) -> None:
            try:
                if both[-2] is None or both[False] is None:
                    return
                print(1 // count)
            finally:
                print(both[-2] is None, both[0] is None)

        alias("a")
        cleans(0)
        handles("z")
        deletes(0)
        holds()
        indexes(pair(0), 1)
    "#}), @"
    input.py:7:15: error[unsupported-syntax] reading `value` where a `try` statement that ends early can leave another type is not supported yet
    input.py:17:11: error[unsupported-syntax] reading `state` where a `try` statement that ends early can leave another type is not supported yet
    input.py:22:15: error[unsupported-syntax] reading `state` where a `try` statement that ends early can leave another type is not supported yet
    input.py:33:11: error[unsupported-syntax] reading `state` where a `try` statement that ends early can leave another type is not supported yet
    input.py:44:11: error[possibly-unbound] reading `name` before every path assigns it is not supported
    input.py:54:15: error[unsupported-syntax] reading `both` where a `try` statement that ends early can leave another type is not supported yet
    input.py:66:15: error[unsupported-syntax] reading `both` where a `try` statement that ends early can leave another type is not supported yet
    input.py:66:33: error[unsupported-syntax] reading `both` where a `try` statement that ends early can leave another type is not supported yet
    ");
}

// The gate does not follow the paths itself, so it also rejects safe reads.
#[test]
fn rejects_reads_that_ty_cannot_show_to_be_safe() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def rebinds(name: str | None, count: int) -> int:
            if name is None:
                return 0
            try:
                name = name + "x"
                return 1 // count
            finally:
                print(len(name))

        def replaces(count: int) -> None:
            for index in range(3):
                try:
                    print(1 // count)
                    state = "a"
                finally:
                    state = None
                    if index == 1:
                        continue
                    state = "b"
                print(state + "!")

        def compares(limit: int) -> None:
            for number in range(limit):
                try:
                    if number == 6:
                        continue
                    print(str(number))
                finally:
                    if number == 6:
                        print("six", number)

        rebinds("a", 1)
        replaces(1)
        compares(8)
    "#}), @"
    input.py:8:19: error[unsupported-syntax] reading `name` where a `try` statement that ends early can leave another type is not supported yet
    input.py:20:15: error[unsupported-syntax] reading `state` where a `try` statement that ends early can leave another type is not supported yet
    input.py:30:30: error[unsupported-syntax] reading `number` where a `try` statement that ends early can leave another type is not supported yet
    input.py:30:30: error[unsupported-type] `number` has type Never
    ");
}

#[test]
fn rejects_clauses_that_ty_finds_unreachable() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import NoReturn

        def formats(value: int, spec: str) -> str:
            try:
                return f"{value:{spec}}"
            except ValueError:
                return "bad"

        def cleans(value: int) -> str:
            try:
                try:
                    return f"{value}"
                finally:
                    pass
            except ValueError:
                return "bad"

        def stop() -> NoReturn:
            raise ValueError

        def fails() -> None:
            try:
                stop()
            finally:
                print("last")

        print(formats(1, "z"))
        fails()
    "#}), @"
    input.py:6:5: error[unsupported-syntax] `except` clause that ty reports as unreachable is not supported yet
    input.py:15:5: error[unsupported-syntax] `except` clause that ty reports as unreachable is not supported yet
    input.py:25:9: error[unsupported-syntax] `finally` clause that only an exception reaches is not supported yet
    ");
}

#[test]
fn an_uncaught_group_from_an_except_star_clause_prints_its_nested_exceptions() {
    for python in RELEASES {
        differential::native_stderr(
            indoc! {r#"
                def main() -> None:
                    print("start")
                    try:
                        raise ExceptionGroup("outer", [ValueError("a"), TypeError("b")])
                    except* ValueError:
                        raise KeyError("k")

                main()
            "#},
            python,
            indoc! {"
                ExceptionGroup:  (2 sub-exceptions)
                  KeyError: 'k'
                  ExceptionGroup: outer (1 sub-exception)
                    TypeError: b
            "},
        );
    }
}

#[test]
fn a_clause_that_cannot_raise_binds_its_names() {
    differential::compare(indoc! {r#"
        def word() -> str:
            try:
                text = "a"
            except ValueError:
                text = "b"
            return text

        print(word())
        try:
            items = [1, 2]
        except ValueError:
            items = []
        print(items)
    "#});
}

#[test]
fn a_clause_in_a_loop_deletes_and_binds_a_name() {
    differential::compare(indoc! {r#"
        def deletes(count: int) -> int:
            total = 0
            text = "a"
            other = "b"
            for index in range(count):
                print(text, other)
                try:
                    del text
                    text = str(10 // index)
                    if index == 2:
                        continue
                except ZeroDivisionError:
                    text = "zero"
                finally:
                    total += 1
                    del other
                    other = "c"
            print(text, other)
            return total

        print(deletes(4))
    "#});
}
