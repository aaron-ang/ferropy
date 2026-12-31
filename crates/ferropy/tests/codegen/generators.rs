use indoc::indoc;

use crate::differential;
use crate::support::{self, Program, SNAPSHOT_RELEASE};

#[test]
fn functions_that_yield() {
    differential::compare(include_str!("../fixtures/generator_functions.py"));
}

#[test]
fn bodies_suspend_in_every_statement() {
    differential::compare(include_str!("../fixtures/generator_bodies.py"));
}

#[test]
fn consumers_resume_with_values_and_exceptions() {
    differential::compare(include_str!("../fixtures/generator_protocol.py"));
    differential::compare(include_str!("../fixtures/generator_errors.py"));
}

#[test]
fn yields_give_values_in_every_expression() {
    differential::compare(include_str!("../fixtures/generator_values.py"));
    differential::compare(include_str!("../fixtures/generator_none.py"));
    differential::compare(include_str!("../fixtures/generator_operands.py"));
}

#[test]
fn generators_return_values() {
    differential::compare(include_str!("../fixtures/generator_results.py"));
}

#[test]
fn delegation_forwards_to_generators() {
    differential::compare(include_str!("../fixtures/generator_delegation.py"));
}

#[test]
fn generators_keep_the_arguments_that_they_do_not_read() {
    differential::compare(include_str!("../fixtures/generator_arguments.py"));
}

#[test]
fn delegation_ignores_unrelated_classes() {
    differential::compare(include_str!("../fixtures/generator_closable.py"));
}

#[test]
fn values_that_the_annotation_leaves_out_raise_type_error() {
    // CPython checks no types here. ty declares what `send` gives as `int`, but
    // `next` gives `None`, and knows no type for `value`.
    differential::native_prints(
        indoc! {r#"
        from collections.abc import Generator


        def counted() -> Generator[int, int, str]:
            sent = yield 1
            return str(sent + 1)


        def main() -> None:
            asked = counted()
            next(asked)
            try:
                next(asked)
            except TypeError:
                print("TypeError")
            told = counted()
            next(told)
            try:
                told.send(1)
            except StopIteration as stop:
                try:
                    count: int = stop.value
                    print(count)
                except TypeError:
                    print("TypeError")


        main()
    "#},
        SNAPSHOT_RELEASE,
        "TypeError\nTypeError\n",
    );
}

#[test]
fn resuming_with_none_checks_the_whole_send_or_return_type() {
    // CPython checks no types here.
    differential::native_prints(
        indoc! {r#"
        from collections.abc import Generator


        class A:
            pass


        class B:
            pass


        def classes() -> Generator[int, A | B, None]:
            print(isinstance((yield 1), A))


        def scalars() -> Generator[int, int | str, None]:
            print((yield 1))


        def real() -> Generator[int, float, None]:
            print((yield 1))


        def returns() -> Generator[int, None, A | B]:
            yield 1
            return A()


        def delegates(items: Generator[int, None, A | B]) -> Generator[int, None, None]:
            print(isinstance((yield from items), A))


        def main() -> None:
            first = classes()
            second = scalars()
            third = real()
            print(next(first), next(second), next(third))
            try:
                next(first)
            except TypeError:
                print("classes")
            try:
                next(second)
            except TypeError:
                print("scalars")
            try:
                next(third)
            except TypeError:
                print("float")
            items = returns()
            print(list(delegates(items)))
            try:
                next(delegates(items))
            except TypeError:
                print("finished")


        main()
    "#},
        SNAPSHOT_RELEASE,
        "1 1 1\nclasses\nscalars\nfloat\nTrue\n[1]\nfinished\n",
    );
}

// Each line marks which of the values an annotation admits: `True`, 3, 1.5, 2j,
// "s", `None`, a list, objects of `A`, `B` and `C`, three exceptions, and bytes.
#[test]
fn annotations_admit_only_values_of_their_types() {
    // CPython checks no types here.
    differential::native_prints(
        include_str!("../fixtures/annotation_checks.py"),
        SNAPSHOT_RELEASE,
        indoc! {"
            bool y-------------
            int yy------------
            float yyy-----------
            complex yyyy----------
            int|None yy---y--------
            float|None yyy--y--------
            int|str yy--y---------
            float|list|None yyy--yy-------
            B|C --------yy----
            KeyError ----------y---
            KeyError|MyErr|A -------yy-y-y-
            KeyboardInterrupt|int yy------------
            object yyyyyyyyyyyyyy
            p int yy------------
            p float yyy-----------
            p complex yyyy----------
            p int|str yy--y---------
            p KeyError|None -----y----y---
            p B|C --------yy----
        "},
    );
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
            return 2


        def held() -> Generator[int, Generator[int], Iterator[int]]:
            yield 1
            return iter([1])


        def unknown(items: Iterator[int]) -> Iterator[int]:
            sent = yield from items
            print(sent)


        def deferred() -> Iterator[int]:
            later = lambda: (yield 1)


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
    input.py:6:12: error[invalid-explicit-return] Return type does not match returned value: expected `str`, found `Literal[2]`
    input.py:15:12: error[dynamic-type] `yield from items` has type Unknown
    input.py:19:19: error[invalid-implicit-return] Function always implicitly returns `None`, which is not assignable to return type `Iterator[int]`
    input.py:20:13: error[unsupported-syntax] lambda that yields is not supported
    input.py:24:11: error[invalid-yield] Yield type `Literal["a"]` does not match annotated yield type `int`
    input.py:25:16: error[invalid-yield] Yield type `str` does not match annotated yield type `int`
    input.py:28:5: error[missing-annotation] unannotated return for `unannotated`
    input.py:37:9: error[unsupported-syntax] `finally` clause that only an exception reaches is not supported yet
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
    input.py:10:15: error[unsupported-syntax] function that suspends and reads `limit`, which may hold another value when the function resumes is not supported yet
    input.py:16:12: error[unsupported-syntax] function that suspends and reads `on`, which may hold another value when the function resumes is not supported yet
    input.py:26:19: error[unsupported-syntax] function that suspends and reads `n`, which may hold another value when the function resumes is not supported yet
    ");
}

#[test]
fn rejects_delegation_to_objects_that_the_runtime_cannot_forward_to() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterator


        class Plain:
            def __iter__(self) -> 'Plain':
                return self

            def __next__(self) -> int:
                raise StopIteration


        class Closable(Plain):
            def close(self) -> None:
                pass


        class Items:
            def __iter__(self) -> Iterator[int]:
                yield 1


        class Restarts:
            def __iter__(self) -> Closable:
                return Closable()

            def __next__(self) -> int:
                raise StopIteration


        class Source:
            def __iter__(self) -> Restarts:
                return Restarts()


        class Makes:
            @staticmethod
            def fixed() -> Iterator[int]:
                yield 1

            def items(self) -> Iterator[int]:
                yield 1


        class Overrides(Makes):
            @staticmethod
            def fixed() -> Iterator[int]:
                return iter([1])

            def items(self) -> Iterator[int]:
                return iter([1])


        class Reverses:
            def __reversed__(self) -> Closable:
                return Closable()


        def backwards(items: Reverses) -> Iterator[int]:
            yield from reversed(items)


        def objects(plain: Plain, either: Plain | list[int]) -> Iterator[int]:
            yield from plain
            yield from iter(plain)
            yield from either


        def generic[T: Plain](value: T) -> Iterator[int]:
            yield from value


        def unrelated(value: Items | Closable) -> Iterator[int]:
            yield from value


        def restarts(source: Source) -> Iterator[int]:
            yield from iter(source)


        def calls(makes: Makes, items: Iterator[int]) -> Iterator[int]:
            yield from makes.fixed()
            yield from makes.items()
            yield from items
    "}), @"
    input.py:59:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Closable`, which has `send`, `throw` or `close` is not supported
    input.py:63:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Closable`, which has `send`, `throw` or `close` is not supported
    input.py:64:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Closable`, which has `send`, `throw` or `close` is not supported
    input.py:65:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Closable`, which has `send`, `throw` or `close` is not supported
    input.py:69:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Closable`, which has `send`, `throw` or `close` is not supported
    input.py:73:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Closable`, which has `send`, `throw` or `close` is not supported
    input.py:77:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Closable`, which has `send`, `throw` or `close` is not supported
    input.py:81:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Closable`, which has `send`, `throw` or `close` is not supported
    input.py:82:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Closable`, which has `send`, `throw` or `close` is not supported
    input.py:83:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Closable`, which has `send`, `throw` or `close` is not supported
    ");
}

#[test]
fn rejects_what_generator_methods_do_not_support() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Generator


        class Channel:
            def __iter__(self) -> 'Channel':
                return self

            def __next__(self) -> int:
                raise StopIteration

            def send(self, value: int) -> int:
                return value


        def forwards(channel: Channel) -> Generator[int]:
            yield from channel


        def drives(steps: Generator[int, int, str]) -> None:
            steps.throw(ValueError, ValueError('a'), None)
            send = steps.send
            try:
                next(steps)
            except StopIteration as stop:
                print(stop.value)
                value = stop.value
                nested: Generator[int] = stop.value
                stop.value += 1
    "}), @"
    input.py:16:16: error[unsupported-syntax] `yield from` over a value that may be an object of `Channel`, which has `send`, `throw` or `close` is not supported
    input.py:20:5: error[unsupported-syntax] `throw` with several arguments is not supported
    input.py:21:12: error[unsupported-syntax] attribute access is not supported yet
    input.py:25:15: error[unsupported-syntax] `value` of a `StopIteration` outside an assignment to a variable with an annotation other than `Final` is not supported
    input.py:26:17: error[unsupported-syntax] `value` of a `StopIteration` outside an assignment to a variable with an annotation other than `Final` is not supported
    input.py:28:9: error[unsupported-syntax] `value` of a `StopIteration` outside an assignment to a variable with an annotation other than `Final` is not supported
    ");
}

#[test]
fn containers_and_attributes_hold_generators() {
    differential::compare(include_str!("../fixtures/generator_containers.py"));
    differential::compare(include_str!("../fixtures/generator_uses.py"));
    differential::compare(include_str!("../fixtures/generator_unpacking.py"));
}

#[test]
fn dropping_a_container_closes_its_generators() {
    differential::compare(include_str!("../fixtures/generator_drops.py"));
}

#[test]
fn generators_are_finished_while_their_variables_drop() {
    differential::compare(include_str!("../fixtures/generator_endings.py"));
}

#[test]
fn iterators_that_are_objects_keep_their_methods() {
    differential::compare(include_str!("../fixtures/generator_objects.py"));
}

#[test]
fn stored_functions_take_and_return_generators() {
    differential::compare(include_str!("../fixtures/generator_callables.py"));
    differential::compare(include_str!("../fixtures/generator_dunders.py"));
}

#[test]
fn generators_read_the_last_value_of_a_comprehension_variable() {
    differential::compare(include_str!("../fixtures/generator_comprehensions.py"));
    differential::compare(include_str!(
        "../fixtures/generator_comprehension_targets.py"
    ));
}

#[test]
fn rejects_what_an_iterator_that_may_be_an_object_decides() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterable, Iterator


        class Count:
            def __iter__(self) -> 'Count':
                return self

            def __next__(self) -> int:
                raise StopIteration

            def __contains__(self, value: int) -> bool:
                return True


        def contains(values: Iterator[int] | int) -> bool:
            if isinstance(values, int):
                return False
            return 2 in values


        def either(values: Iterable[int] | int) -> None:
            pass


        contains(Count())
    "}), @"
    input.py:18:12: error[unsupported-syntax] `in` on an iterator that can be a `Count` object with a `__contains__` is not supported
    input.py:21:20: error[unsupported-type] `Iterable[int] | int` has type Iterable[int] | int
    ");
}

#[test]
fn modules_share_generators() {
    differential::compare(Program::from([
        (
            "input.py",
            "import numbers_\nprint(next(numbers_.g), list(numbers_.g))\n",
        ),
        ("numbers_.py", "g = (x * 2 for x in range(3))\n"),
    ]));
}

// Python leaves the text of generators and iterators unspecified, so CPython's
// addresses stay out of it.
#[test]
fn generators_print_without_an_address() {
    differential::native_prints(
        indoc! {"
            print([iter([1]), zip([1]), (n for n in [1])])
        "},
        SNAPSHOT_RELEASE,
        "[<list_iterator object>, <zip object>, <generator object>]\n",
    );
}
