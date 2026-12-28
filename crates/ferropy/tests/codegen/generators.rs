use indoc::indoc;

use crate::differential;
use crate::support::{self, SNAPSHOT_RELEASE};

#[test]
fn functions_that_yield() {
    differential::compare(include_str!("../fixtures/generator_functions.py"));
}

#[test]
fn bodies_suspend_in_every_statement() {
    differential::compare(include_str!("../fixtures/generator_bodies.py"));
}

#[test]
fn stop_iteration_leaves_a_generator_as_runtime_error() {
    differential::compare(include_str!("../fixtures/stop_iteration.py"));
    differential::compare_error(indoc! {r#"
        from collections.abc import Iterator


        def leak() -> Iterator[int]:
            yield 1
            raise StopIteration("end")


        for item in leak():
            print(item)
    "#});
}

#[test]
fn consumers_change_what_a_suspended_body_reads() {
    differential::compare(include_str!("../fixtures/generator_interleaving.py"));
}

#[test]
fn parameters_of_every_kind() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator
        from typing import TypeVar

        T = TypeVar("T")


        def each(first: int, /, *rest: int, step: int = 1, **named: str) -> Iterator[int]:
            try:
                yield first * step
                yield from rest
                for name in named:
                    yield len(named[name])
            finally:
                print("closed", len(rest), step)


        def values(*args: T, **named: T) -> Iterator[T]:
            yield from args
            yield from named.values()


        def sizes(*lists: list[int]) -> Iterator[int]:
            for items in lists:
                yield len(items)


        print([n for n in each(1, 2, 3, name="abc")], [n for n in each(1, step=2)])
        for n in each(*[1, 2, 3], step=5):
            if n == 2:
                break
        print([n + 1 for n in values(1, 2, last=3)], [s + "!" for s in values("a")])
        shared = [1]
        lists = [shared, []]
        made = sizes(*lists)
        shared.append(2)
        lists.append([])
        print([n for n in made])
    "#});
}

#[test]
fn shared_variables_change_while_a_body_is_suspended() {
    differential::compare(indoc! {"
        from collections.abc import Iterator

        last = 0


        def track(count: int) -> Iterator[int]:
            global last
            try:
                for last in range(count):
                    yield last
            finally:
                last -= 100


        for n in track(5):
            last += 10
            print(n, last)
            if n == 1:
                break
        print(last)


        def outer() -> int:
            total = 0

            def add(count: int) -> Iterator[int]:
                nonlocal total
                own = 0

                def bump() -> None:
                    nonlocal own
                    own += 1

                for n in range(count):
                    bump()
                    total += own
                    yield total

            first = add(3)
            second = add(2)
            for a in first:
                for b in second:
                    print(a, b)
                total += 10
            return total


        print(outer())
    "});
}

#[test]
fn variables_keep_their_generators_open() {
    differential::compare(indoc! {"
        from collections.abc import Iterable, Iterator


        def items(log: list[str], name: str) -> Iterator[int]:
            try:
                yield 1
                yield 2
            finally:
                log.append(name)


        def pull(values: Iterable[int]) -> None:
            for value in values:
                print(value)
                return


        def run(log: list[str]) -> None:
            generator = items(log, 'local')
            pull(generator)
            print(log)
            iterable: Iterable[int] = items(log, 'iterable')
            pull(iterable)
            print(log)
            for value in items(log, 'deleted'):
                again = items(log, str(value))
                pull(again)
                del again
                print(log)


        log: list[str] = []
        run(log)
        print(sorted(log))
        module = items(log, 'module')
        for value in module:
            break
        print(sorted(log))
    "});
}

#[test]
fn closing_can_read_the_variable_that_held_the_generator() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def items(name: str) -> Iterator[int]:
            try:
                yield 1
                yield 2
            finally:
                print(name, 'closes')
                advance()


        def quiet() -> Iterator[int]:
            try:
                yield 1
            finally:
                seen.append(1)


        def advance() -> None:
            for value in held:
                print(value)
                return


        seen: list[int] = []
        held = items('first')
        advance()
        held = items('second')
        advance()
        held = quiet()
        advance()
    "});
}

#[test]
fn a_delegate_that_ignores_closing_stays_open() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def stubborn() -> Iterator[int]:
            try:
                yield 1
            except GeneratorExit:
                yield 2
                yield 3


        def delegates(items: Iterator[int]) -> Iterator[int]:
            yield from items


        shared = stubborn()
        for item in delegates(shared):
            print(item)
            break
        print([item for item in shared])
    "});
}

#[test]
fn temporary_values_are_dropped_before_other_code_runs() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        class Box:
            def __init__(self, n: int) -> None:
                self.n = n
                self.items = [n, n + 1]

            def __del__(self) -> None:
                print('drop', self.n)


        def numbers() -> Iterator[int]:
            yield Box(1).n
            print('resumed')
            yield Box(2).n
            yield from Box(5).items
            for n in Box(6).items:
                yield n


        for n in numbers():
            print(n)
        stored = (Box(x + y).n for x in [3, 4] for y in (0, 10) if x + y != 13)
        for n in stored:
            print(n)
        inner = (y for x in [7, 9] for y in Box(x).items)
        for n in inner:
            print(n)
        for n in Box(11).items:
            print(n)
    "});
}

#[test]
fn closing_reports_the_exceptions_that_no_code_can_handle() {
    let program = indoc! {"
        from collections.abc import Iterator


        def broken() -> Iterator[int]:
            try:
                yield 1
            finally:
                raise ValueError('lost')


        def stubborn() -> Iterator[int]:
            try:
                yield 1
            except GeneratorExit:
                yield 2


        for _ in broken():
            break
        for _ in stubborn():
            break
        print('end')
    "};
    let dir = support::test_dir();
    let (_, _, native) = differential::execute(&dir, program, SNAPSHOT_RELEASE);
    assert!(native.status.success());
    assert_eq!(
        String::from_utf8_lossy(&native.stdout),
        support::text_mode("end\n")
    );
    let stderr = String::from_utf8_lossy(&native.stderr);
    assert!(stderr.contains("ValueError: lost"), "{stderr}");
    assert!(
        stderr.contains("RuntimeError: generator ignored GeneratorExit"),
        "{stderr}"
    );
}

#[test]
fn rejects_what_generators_cannot_hand_back() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Generator, Iterator


        def value() -> Generator[int, None, str]:
            yield 1
            return 'a'


        def sent() -> Generator[int, int, None]:
            x = yield 1
            print(x, (yield 2))


        def result() -> Generator[int, None, None]:
            x = yield from value()
            print(x)


        def wrong() -> Iterator[int]:
            yield 'a'
            yield from ['b']


        def unannotated():
            yield 1


        def endless() -> Iterator[int]:
            try:
                while True:
                    yield 1
            finally:
                print('cleanup')
    "}), @r#"
    input.py:6:12: error[unsupported-syntax] returning a value from a function that yields is not supported
    input.py:10:9: error[unsupported-syntax] value of a `yield` expression is not supported
    input.py:11:15: error[unsupported-syntax] value of a `yield` expression is not supported
    input.py:15:9: error[unsupported-syntax] value of a `yield` expression is not supported
    input.py:15:20: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, a `yield from`, an argument of the program's own function, `set()`, `frozenset()`, a set method, the iterable of `min()`, `max()` or `sorted()`, or an argument of `iter()` or `next()` is not supported yet
    input.py:20:11: error[invalid-yield] Yield type `Literal["a"]` does not match annotated yield type `int`
    input.py:21:16: error[invalid-yield] Yield type `str` does not match annotated yield type `int`
    input.py:24:5: error[missing-annotation] unannotated return for `unannotated`
    input.py:33:9: error[unsupported-syntax] `finally` clause that only an exception reaches is not supported yet
    "#);
}

#[test]
fn rejects_narrowing_that_a_consumer_can_undo() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterator

        limit: int | None = 3
        on = False


        def narrowed() -> Iterator[int]:
            if limit is not None:
                yield 0
                yield limit + 1


        def literal() -> Iterator[int]:
            if not on:
                yield 1
                if on:
                    yield 2


        def outer() -> None:
            n: int | None = 1

            def inner() -> Iterator[int]:
                if n is not None:
                    yield 0
                    yield n + 1

            for x in inner():
                n = None


        for x in narrowed():
            limit = None
        for x in literal():
            on = True
        outer()
    "}), @"
    input.py:10:15: error[unsupported-syntax] function that yields and reads `limit`, which may hold another value when the function resumes is not supported yet
    input.py:16:12: error[unsupported-syntax] function that yields and reads `on`, which may hold another value when the function resumes is not supported yet
    input.py:26:19: error[unsupported-syntax] function that yields and reads `n`, which may hold another value when the function resumes is not supported yet
    ");
}

#[test]
fn rejects_reading_the_value_of_a_yield() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterator


        def matched(n: int) -> Iterator[int]:
            match (yield 1):
                case None:
                    yield 2
            match n:
                case 1 if (yield 3):
                    yield 4


        def tested() -> Iterator[int]:
            assert (yield 1) is None, (yield 2)
            while (yield 3):
                pass
            if (sent := (yield 4)) is None:
                print(sent)
            (dropped := (yield 5))


        def items() -> Iterator[int]:
            yield 1


        for n in matched(1):
            print(n)
        for n in tested():
            print(n)
        (held := items())
        match items():
            case _:
                pass
        print(*items())
    "}), @"
    input.py:5:12: error[unsupported-syntax] value of a `yield` expression is not supported
    input.py:9:20: warning[redundant-condition] Expression `yield 3` is always falsy (has type `None`)
    input.py:9:20: error[unsupported-syntax] value of a `yield` expression is not supported
    input.py:14:13: error[unsupported-syntax] value of a `yield` expression is not supported
    input.py:15:12: warning[redundant-condition] Expression `yield 3` is always falsy (has type `None`)
    input.py:15:12: error[unsupported-syntax] value of a `yield` expression is not supported
    input.py:17:18: error[unsupported-syntax] value of a `yield` expression is not supported
    input.py:19:18: error[unsupported-syntax] value of a `yield` expression is not supported
    input.py:30:2: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, a `yield from`, an argument of the program's own function, `set()`, `frozenset()`, a set method, the iterable of `min()`, `max()` or `sorted()`, or an argument of `iter()` or `next()` is not supported yet
    input.py:30:10: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, a `yield from`, an argument of the program's own function, `set()`, `frozenset()`, a set method, the iterable of `min()`, `max()` or `sorted()`, or an argument of `iter()` or `next()` is not supported yet
    input.py:31:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, a `yield from`, an argument of the program's own function, `set()`, `frozenset()`, a set method, the iterable of `min()`, `max()` or `sorted()`, or an argument of `iter()` or `next()` is not supported yet
    input.py:34:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, a `yield from`, an argument of the program's own function, `set()`, `frozenset()`, a set method, the iterable of `min()`, `max()` or `sorted()`, or an argument of `iter()` or `next()` is not supported yet
    input.py:34:8: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, a `yield from`, an argument of the program's own function, `set()`, `frozenset()`, a set method, the iterable of `min()`, `max()` or `sorted()`, or an argument of `iter()` or `next()` is not supported yet
    ");
}
