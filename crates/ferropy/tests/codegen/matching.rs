//! `match` statements.

use indoc::indoc;

use crate::differential;

#[test]
fn values_and_singletons() {
    differential::compare(indoc! {r#"
        def kind(value: float | complex | str | bytes | list[int] | None) -> str:
            match value:
                case None:
                    return "none"
                case True:
                    return "true"
                case False:
                    return "false"
                case 0 | -1:
                    return "integer"
                case 2.5 | 1 + 2j:
                    return "number"
                case "a" "b":
                    return "text"
                case b"ab":
                    return "bytes"
                case _:
                    return "other"


        for value in (None, True, False, 0, 0.0, -1, 2.5, 1 + 2j, "ab", b"ab", 1, "a", [0]):
            print(kind(value))


        def text(value: str) -> int:
            match value:
                case "a" | "b":
                    return 1
                case "c":
                    return 2
            return 3


        def number(value: int) -> str:
            match value:
                case 0:
                    return "zero"
                case 1.0:
                    return "one"
                case True:
                    return "never"
                case 2 as two:
                    return f"{two}"
                case other:
                    return f"other {other}"


        def tagged(value: int) -> str:
            match value:
                case True:
                    return "true"
                case False as no:
                    return f"{no}"
                case _:
                    return "integer"


        print([tagged(value) for value in (True, False, 1, 0)])


        def real(value: float) -> str:
            match value:
                case 1 as x:
                    return f"one {x}"
                case x if x > 1:
                    return f"more {x}"
                case _:
                    return "less"


        def flag(value: bool) -> str:
            match value:
                case True:
                    return "yes"
                case False:
                    return "no"


        print([text(value) for value in ["a", "b", "c", "d"]])
        print([number(value) for value in [0, 1, 2, 3]])
        print([real(value) for value in [1.0, 1, 2.5, 0.5]])
        print(flag(True), flag(False))
    "#});
}

#[test]
fn sequences() {
    differential::compare(indoc! {r#"
        def shape(
            value: list[int | str | list[int]]
            | tuple[int | str | tuple[int, int], ...]
            | str
            | bytes
            | dict[int, int]
            | set[int]
            | None,
        ) -> str:
            match value:
                case []:
                    return "empty"
                case [1]:
                    return "one"
                case (1, _):
                    return "pair"
                case [[_, 2], *_]:
                    return "nested"
                case [*_, "end"]:
                    return "end"
                case ["start", *_, _]:
                    return "start"
                case [*_]:
                    return "sequence"
                case _:
                    return "other"


        print(shape([]), shape(()), shape([1]), shape((True,)), shape((1, 2)), shape(((0, 2),)))
        print(shape([[0, 2], 3]), shape([5, "end"]), shape(["end"]), shape(("start",)))
        print(shape(("start", 1)), shape(("start", 1, 2)), shape([7, 8, 9]))
        print(shape("ab"), shape(b"ab"), shape({1: 2}), shape({1}), shape(None))


        def total(items: list[int]) -> int:
            match items:
                case []:
                    return 0
                case [first, *rest]:
                    rest.append(0)
                    return first + total(rest[:-1])
            return -1


        items = [1, 2, 3]
        print(total(items), items)


        def ends(items: tuple[int, ...]) -> list[int]:
            match items:
                case first, *middle, last:
                    return [first, len(middle), *middle, last]
                case (only,):
                    return [only]
            return []


        print(ends((1, 2, 3, 4)), ends((1, 2)), ends((1,)), ends(()))


        def point(pair: tuple[int, str]) -> str:
            match pair:
                case (0, name) | (_, "zero" as name):
                    return name
                case (n, name) as whole:
                    return f"{n} {name} {whole}"


        print(point((0, "a")), point((1, "zero")), point((2, "b")))
        x, y = 1, 2
        match x, y:
            case a, b:
                print(a + b)
    "#});
}

#[test]
fn mappings() {
    differential::compare(indoc! {r#"
        def read(data: dict[str, int]) -> str:
            match data:
                case {"a": 1, "b": b}:
                    return f"b {b}"
                case {"a": a, **rest}:
                    rest["new"] = a
                    return f"{a} {rest}"
                case {"c": _}:
                    return "c"
                case {}:
                    return "mapping"


        data = {"a": 2, "z": 3}
        print(read({"a": 1, "b": 5, "c": 6}), read(data), data, read({"c": 1}), read({}))


        def mixed(value: dict[int, str] | dict[float, str] | dict[str | None, tuple[int, int] | dict[str, bool]] | list[int] | int) -> str:
            match value:
                case {1: "x"}:
                    return "one"
                case {None: [_, _], "k": {"deep": True}}:
                    return "deep"
                case {}:
                    return "mapping"
                case _:
                    return "other"


        print(mixed({True: "x"}), mixed({1.0: "x"}), mixed({None: (1, 2), "k": {"deep": True}}))
        print(mixed({1: "y"}), mixed([]), mixed(1))
    "#});
}

#[test]
fn guards_and_bindings() {
    differential::compare(indoc! {r#"
        def side(name: str, value: int) -> int:
            print(name)
            return value


        match side("subject", 3):
            case x if side("first", x) > 5:
                print("large")
            case y if (z := side("second", y)) == 3:
                print("three", y, z)
            case _:
                print("never")


        def after(pair: tuple[int, int]) -> int:
            x = 0
            match pair:
                case (x, 1):
                    pass
                case (1, x) if x > 5:
                    pass
            return x


        print(after((7, 1)), after((1, 3)), after((1, 9)), after((2, 2)))


        def all_bind(value: int) -> str:
            match value:
                case 0:
                    name = "zero"
                case 1:
                    early = "one"
                    return early
                case n:
                    name = f"n{n}"
            return name


        print(all_bind(0), all_bind(1), all_bind(2))


        def loop(commands: list[tuple[str, int]]) -> int:
            total = 0
            for command in commands:
                match command:
                    case ("stop", _):
                        break
                    case ("skip", _):
                        continue
                    case ("add", n):
                        total += n
                    case (_, n) if n < 0:
                        total -= 1
                total *= 2
            else:
                total = -total
            return total


        print(loop([("add", 1), ("skip", 5), ("other", -1), ("stop", 0), ("add", 9)]))
        print(loop([("add", 1), ("other", 3)]))
    "#});
}

#[test]
fn captures_read_elsewhere() {
    differential::compare(indoc! {"
        def lists(pair: tuple[list[int], list[int]]) -> list[int]:
            match pair:
                case (left, right):
                    left.append(1)
                    both = [value for part in (left, right) for value in part]
                    left.append(2)
                    return [*both, *left]
            return []


        left = [0]
        print(lists((left, [5])), left)


        match [10, 20]:
            case [low, high]:
                pass


        def width() -> int:
            return high - low


        print(width())
    "});
}

#[test]
fn rejects_class_patterns_and_unreadable_subjects() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable

        def f(value: int | str | list[str]) -> str:
            match value:
                case int():
                    return 'int'
                case [str() as name, _]:
                    return name
            return ''

        def g(h: Callable[[int], int]) -> None:
            match h:
                case _:
                    print(1)

        print(f(1))
        g(abs)
        match (i for i in [1]):
            case _:
                print(1)

        last = 'none'

        def bind(items: list[str]) -> None:
            global last
            match items:
                case [last, *_]:
                    pass

        bind(['x'])
        print(last)
    "}), @"
    input.py:5:14: error[unsupported-syntax] class pattern is not supported yet
    input.py:7:15: error[unsupported-syntax] class pattern is not supported yet
    input.py:12:11: error[unsupported-type] `h` has type (int, /) -> int
    input.py:18:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, a `yield from`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    input.py:31:7: error[unsupported-syntax] narrowing `last`, which a function can rebind, instead of a local variable is not supported
    ");
}

#[test]
fn match_statements_around_try() {
    differential::compare(indoc! {r#"
        def parse(pairs: list[tuple[str, int]]) -> list[str]:
            log: list[str] = []
            for pair in pairs:
                try:
                    match pair:
                        case ("stop", _):
                            break
                        case ("skip", n):
                            log.append(f"skip {n}")
                            continue
                        case ("divide", n):
                            log.append(f"{10 // n}")
                        case (_, n) if 10 // n > 5:
                            log.append("small")
                        case _:
                            log.append("other")
                except ZeroDivisionError:
                    match pair:
                        case ("divide", _):
                            log.append("zero")
                        case (name, _):
                            log.append(f"{name} zero")
                finally:
                    match len(log):
                        case 1:
                            log.append("first")
                        case _:
                            log.append(f"size {len(log)}")
            return log


        print(parse([("divide", 3), ("skip", 1), ("divide", 0), ("x", 0), ("x", 1), ("x", 9)]))
        print(parse([("divide", 3), ("stop", 1), ("x", 1)]))


        def inside(pair: tuple[int, int]) -> int:
            match pair:
                case (0, n):
                    try:
                        return 1 // n
                    except ZeroDivisionError:
                        return n - 1
                case (n, 0):
                    try:
                        n += 1
                    finally:
                        print("finally", pair)
                    return n
            return 0


        print(inside((0, 1)), inside((0, 0)), inside((4, 0)), inside((1, 1)))
    "#});
}

#[test]
fn captures_read_around_try() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def f(items: list[int]) -> None:
            n = 0
            for item in items:
                try:
                    match item:
                        case n if n > 1:
                            break
                        case _:
                            n = 0
                finally:
                    values = (1, "a")
                    print(values[n])


        def g(value: int | str, limit: int) -> None:
            last = limit
            try:
                match value:
                    case last if limit > 5:
                        last = limit
                    case _:
                        return
            finally:
                print(last)


        f([1, 2])
        g("a", 0)
    "#}), @"
    input.py:12:26: error[unsupported-syntax] reading `n` where a `try` statement that ends early can leave another type is not supported yet
    input.py:24:15: error[unsupported-syntax] reading `last` where a `try` statement that ends early can leave another type is not supported yet
    ");
}
