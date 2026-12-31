use indoc::indoc;

use crate::differential;
use crate::support::SNAPSHOT_RELEASE;

#[test]
fn async_functions_and_their_calls() {
    differential::compare(include_str!("../fixtures/coroutine_calls.py"));
}

#[test]
fn awaits_in_every_statement_and_expression() {
    differential::compare(include_str!("../fixtures/coroutine_operands.py"));
}

#[test]
fn awaits_of_recursive_and_overridden_functions() {
    differential::compare(include_str!("../fixtures/coroutine_cycles.py"));
}

#[test]
fn awaits_of_objects_suspend_and_close() {
    differential::compare(include_str!("../fixtures/coroutine_awaitables.py"));
}

#[test]
fn coroutines_and_async_functions_are_values() {
    differential::compare(include_str!("../fixtures/coroutine_values.py"));
}

#[test]
fn coroutines_in_containers_and_attributes() {
    differential::compare(include_str!("../fixtures/coroutine_containers.py"));
}

#[test]
fn async_methods_and_decorated_functions_as_callables() {
    differential::compare(include_str!("../fixtures/coroutine_callables.py"));
}

// CPython before 3.14 overflows its stack here.
#[test]
fn long_chains_of_coroutines_drop_without_recursion() {
    differential::native_prints(
        include_str!("../fixtures/coroutine_chains.py"),
        SNAPSHOT_RELEASE,
        "built\nclosed\ndropped\n",
    );
}

#[test]
fn async_with_statements() {
    differential::compare(include_str!("../fixtures/coroutine_managers.py"));
}

#[test]
fn unsupported_async_managers_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from collections.abc import Coroutine
        from typing import Any


        async def entering() -> int:
            return 1


        class Late:
            def __aenter__(self) -> Coroutine[Any, Any, int]:
                return entering()

            async def __aexit__(self, kind: int, error: object, trace: object) -> str:
                print(error)
                return ""


        class Plain:
            def __enter__(self) -> None:
                pass

            def __exit__(self, *args: object) -> None:
                pass


        async def main() -> None:
            async with Late():
                pass
            async with Plain():
                pass
    "#}), @"
    input.py:10:9: error[unsupported-syntax] `__aenter__` that is not `async` is not supported yet
    input.py:13:37: error[unsupported-syntax] `__aexit__` parameter whose annotation is not `type[BaseException] | None`, `TracebackType | None`, `BaseException | None`, `Exception | None` or `object` is not supported
    input.py:13:75: error[unsupported-syntax] `__aexit__` that does not return `bool` or `None` is not supported
    input.py:14:15: error[unsupported-syntax] reading `error`, a parameter of `__aexit__` that has no type of its own, other than to test it or pass it to `super().__aexit__` is not supported
    input.py:27:16: error[invalid-context-manager] Object of type `Late` cannot be used with `async with` because it does not correctly implement `__aexit__`
    input.py:29:16: error[invalid-context-manager] Object of type `Plain` cannot be used with `async with` because it does not implement `__aenter__` and `__aexit__`
    ");
}

#[test]
fn async_for_loops_and_comprehensions() {
    differential::compare(include_str!("../fixtures/coroutine_loops.py"));
}

#[test]
fn async_generators_yield_receive_and_raise() {
    differential::compare(include_str!("../fixtures/async_generators.py"));
}

#[test]
fn async_iterators_are_values() {
    differential::compare(include_str!("../fixtures/async_iterators.py"));
}

#[test]
fn async_generators_are_values() {
    differential::compare(include_str!("../fixtures/async_generator_values.py"));
}

#[test]
fn async_generator_methods_and_decorated_functions() {
    differential::compare(include_str!("../fixtures/async_generator_methods.py"));
}

#[test]
fn async_generators_suspend_and_close() {
    differential::compare(include_str!("../fixtures/async_generator_steps.py"));
}

#[test]
fn exceptions_thrown_into_generators_live_as_in_cpython() {
    differential::compare(include_str!("../fixtures/thrown_exceptions.py"));
}

// CPython before 3.13 leaves such a generator running for good.
#[test]
fn closing_a_coroutine_closes_the_async_generator_that_it_awaits() {
    differential::native_prints(
        indoc! {r#"
            from collections.abc import AsyncGenerator, Generator


            class Pause:
                def __await__(self) -> Generator[int, None, None]:
                    yield 1


            async def items() -> AsyncGenerator[int, None]:
                try:
                    await Pause()
                    yield 1
                finally:
                    print("finally")


            async def first(generator: AsyncGenerator[int, None]) -> int:
                return await anext(generator)


            generator = items()
            pending = first(generator)
            pending.send(None)
            pending.close()
            try:
                first(generator).send(None)
            except StopAsyncIteration:
                print("finished")
        "#},
        SNAPSHOT_RELEASE,
        "finally\nfinished\n",
    );
}

#[test]
fn unsupported_async_generators_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from collections.abc import AsyncGenerator, AsyncIterable


        async def count(n: int) -> AsyncGenerator[int, None]:
            yield n


        async def main(items: AsyncIterable[int]) -> None:
            held = anext(count(1))
            sent = count(1).asend(None)
            closing = [g.aclose() for g in [count(1)]]
            advance = anext
            method = count(1).__anext__
            await count(1).athrow(ValueError, ValueError("x"), None)
            print(count(1).ag_running, isinstance(count(1), AsyncGenerator))
    "#}), @"
    input.py:8:23: error[unsupported-type] `AsyncIterable[int]` has type AsyncIterable[int]
    input.py:9:12: error[unsupported-syntax] call of `anext` or of a method of an asynchronous generator outside an `await` is not supported yet
    input.py:10:12: error[unsupported-syntax] call of `anext` or of a method of an asynchronous generator outside an `await` is not supported yet
    input.py:11:16: error[unsupported-syntax] call of `anext` or of a method of an asynchronous generator outside an `await` is not supported yet
    input.py:12:15: error[unsupported-operation] this builtin as a value that a variable or a container holds is not supported yet
    input.py:13:14: error[unsupported-syntax] attribute access is not supported yet
    input.py:14:11: error[unsupported-syntax] `throw` with several arguments is not supported
    input.py:15:11: error[missing-attribute] Object of type `AsyncGenerator[int, None]` has no attribute `ag_running`
    input.py:15:11: error[unsupported-syntax] attribute access is not supported yet
    input.py:15:53: error[unsupported-syntax] `isinstance` with a value other than a class or a tuple is not supported yet
    ");
}

#[test]
fn unsupported_async_iteration_is_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from collections.abc import Awaitable, AsyncIterator


        class Late:
            def __aiter__(self) -> "Late":
                return self

            def __anext__(self) -> Awaitable[int]:
                raise StopAsyncIteration


        class Stream:
            def __aiter__(self) -> AsyncIterator[int]:
                raise ValueError


        class NoNext:
            def __aiter__(self) -> int:
                return 1


        class Wrong:
            async def __aiter__(self) -> "Late":
                return Late()


        class Row:
            def __getitem__(self, i: int) -> int:
                if i > 1:
                    raise IndexError
                return i


        class Rows:
            def __aiter__(self) -> "Rows":
                return self

            async def __anext__(self) -> Row:
                return Row()


        async def main(s: AsyncIterator[int], m: "Rows | Late") -> None:
            async for i in Late():
                pass
            async for i in Stream():
                pass
            async for i in NoNext():
                pass
            async for i in Wrong():
                pass
            async for i in s:
                pass
            async for a, b in Rows():
                pass
            async for i in m:
                pass
            print([a async for a, b in Rows()])
            print(list(x async for x in Rows()))
            g = ([x async for x in Rows()] for _ in range(1))
    "#}), @"
    input.py:8:9: error[unsupported-syntax] `__anext__` that is not `async` is not supported yet
    input.py:18:28: error[unsupported-syntax] `__aiter__` that returns a type other than an iterator is not supported
    input.py:23:15: error[unsupported-syntax] `async` method `__aiter__` is not supported yet
    input.py:47:20: error[not-iterable] Object of type `NoNext` is not async-iterable
    input.py:49:20: error[not-iterable] Object of type `Wrong` is not async-iterable
    input.py:53:23: error[unsupported-syntax] unpacking an object is not supported
    input.py:55:20: error[unsupported-operation] iterator of an object whose classes return different iterators from `__aiter__` is not supported
    input.py:57:32: error[unsupported-syntax] unpacking an object is not supported
    input.py:58:16: error[invalid-argument-type] Argument to `list.__init__` is incorrect: Expected `Iterable[Unknown]`, found `AsyncGeneratorType[Row, None]`
    ");
}

#[test]
fn awaiting_outside_an_async_function_is_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        async def value() -> int:
            return 1


        def plain() -> int:
            return await value()


        print(await value())
    "}), @"
    input.py:6:12: error[invalid-syntax] `await` outside of an asynchronous function
    input.py:9:7: error[invalid-syntax] `await` outside of an asynchronous function
    ");
}

#[test]
fn async_functions_of_other_modules() {
    differential::compare([
        (
            "main.py",
            indoc! {"
            import tasks
            from tasks import Task, double


            async def main() -> int:
                print(await tasks.double(2))
                return await double(await Task(3).run())


            try:
                main().send(None)
            except StopIteration as stop:
                result: int = stop.value
                print(result)
            "},
        ),
        (
            "tasks.py",
            indoc! {"
            async def double(value: int) -> int:
                return value * 2


            class Task:
                def __init__(self, value: int) -> None:
                    self.value = value

                async def run(self) -> int:
                    return await double(self.value)
            "},
        ),
    ]);
}

// Awaiting a call runs its body without creating a coroutine. Only the await
// that closes a cycle allocates.
#[test]
fn awaits_run_the_body_in_place() {
    differential::assert_translation!(indoc! {"
        async def leaf(value: int) -> int:
            return value


        async def even(value: int) -> bool:
            return True if value == 0 else await odd(await leaf(value) - 1)


        async def odd(value: int) -> bool:
            return False if value == 0 else await even(value - 1)
    "});
}

#[test]
fn library_functions_that_never_return_end_a_body() {
    differential::compare_exit(indoc! {r#"
        import sys
        from typing import NoReturn


        async def stop(code: int) -> NoReturn:
            try:
                sys.exit(code)
            except SystemExit:
                print("stop")
                raise


        async def choose(code: int) -> int:
            if code < 0:
                sys.exit("negative")
            if code > 1:
                await stop(code)
            return code


        async def recur(code: int) -> int:
            if code > 3:
                sys.exit(code)
            return await recur(code + 1)


        async def caught(code: int) -> int:
            try:
                return await choose(code)
            except SystemExit as error:
                print("caught", error.code)
                return -1


        async def main() -> None:
            print(await caught(-1), await caught(1), await caught(2))
            try:
                await recur(0)
            except SystemExit as error:
                print("recur", error.code)
            try:
                await stop(5)
            except SystemExit:
                print("main")
                raise


        main().send(None)
    "#});
}

#[test]
fn coroutines_that_nothing_awaits_warn() {
    differential::native_stderr(
        indoc! {r#"
        class Task:
            async def run(self) -> None:
                print("never")


        async def fail() -> int:
            raise ValueError("failed")


        async def main() -> int:
            return await fail()


        fail()
        Task().run()
        stored = [fail()]
        stored.clear()
        main().close()
        main().send(None)
        "#},
        SNAPSHOT_RELEASE,
        "RuntimeWarning: coroutine 'fail' was never awaited\n\
         RuntimeWarning: coroutine 'Task.run' was never awaited\n\
         RuntimeWarning: coroutine 'fail' was never awaited\n\
         ValueError: failed\n",
    );
}

#[test]
fn unsupported_async_functions_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import AsyncIterator, Callable, Coroutine, Iterable
        from typing import Any


        def same(function: Callable[..., Any]) -> Callable[..., Any]:
            return function


        @same
        async def decorated() -> int:
            return 1


        async def generator() -> AsyncIterator[int]:
            yield 1


        async def iterable() -> Iterable[int]:
            return [1]


        async def one() -> int:
            return 1


        def returns() -> Coroutine[Any, Any, int]:
            return one()


        class Base:
            def run(self) -> object:
                return 1


        class Special(Base):
            @property
            async def value(self) -> int:
                return 1

            async def __len__(self) -> int:
                return 1

            async def run(self) -> int:
                return 1
    "}), @"
    input.py:18:25: error[unsupported-syntax] `async` function that returns an `Iterable` is not supported yet
    input.py:37:15: error[unsupported-syntax] `async` method `value` is not supported yet
    input.py:40:15: error[unsupported-syntax] `async` method `__len__` is not supported yet
    ");
}

#[test]
fn unsupported_uses_of_coroutines_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Awaitable, Coroutine, Iterator
        from typing import Any


        async def one() -> int:
            return 1


        def keywords() -> dict[str, int]:
            return {}


        async def items(value: Awaitable[Iterator[int]]) -> None:
            for item in await value:
                print(item)


        async def main(either: Awaitable[int] | int) -> None:
            await either
            stored = one()
            stored.cr_frame
            isinstance(stored, Coroutine)
            stored.close(**keywords())
            print(stored.close())
            stored.send(*[None])
            stored.throw(ValueError(), **keywords())
            send = stored.send
            values = (await one() for _ in [1])
            len(stored)
            stored()


        class Custom(Coroutine[Any, Any, int]):
            pass
    "}), @"
    input.py:19:5: error[dynamic-type] `await either` has type Unknown
    input.py:19:11: error[invalid-await] `Awaitable[int] | int` is not awaitable
    input.py:19:11: error[unsupported-syntax] `await` of anything but a coroutine, an `Awaitable` or an object with an `__await__` is not supported yet
    input.py:21:5: error[unsupported-syntax] attribute access is not supported yet
    input.py:21:5: error[unsupported-syntax] expression statement other than a call, an `await` or a `yield` is not supported
    input.py:22:24: error[unsupported-syntax] `isinstance` with a value other than a class or a tuple is not supported yet
    input.py:23:18: error[unsupported-syntax] `**` unpacking in a call is not supported
    input.py:24:11: error[unsupported-syntax] result of a coroutine's `close` is not supported yet
    input.py:25:17: error[unsupported-syntax] starred argument is not supported yet
    input.py:26:32: error[unsupported-syntax] `**` unpacking in a call is not supported
    input.py:27:12: error[unsupported-syntax] attribute access is not supported yet
    input.py:29:9: error[invalid-argument-type] Argument to function `len` is incorrect: Expected `Sized`, found `CoroutineType[Any, Any, int]`
    input.py:30:5: error[not-callable] Object of type `CoroutineType[Any, Any, int]` is not callable
    input.py:33:14: error[unsupported-syntax] base class from outside the program is not supported yet
    ");
}

#[test]
fn awaits_that_objects_cannot_answer_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Generator, Iterator


        class Plain:
            pass


        class Ready:
            def __await__(self) -> Generator[None, None, int]:
                yield
                return 1


        class Wrong:
            def __await__(self) -> int:
                return 1


        class Late:
            async def __await__(self) -> int:
                return 1


        limit: int | None = 3


        async def narrowed() -> int:
            if limit is not None:
                await Ready()
                return limit
            return 0


        async def main(either: Ready | Plain) -> None:
            await Plain()
            await either
            await Wrong()
            await 1


        limit = None
    "}), @"
    input.py:15:28: error[unsupported-syntax] `__await__` that returns a type other than a generator is not supported
    input.py:20:15: error[unsupported-syntax] `async` method `__await__` is not supported yet
    input.py:20:34: error[unsupported-syntax] `__await__` that returns a type other than a generator is not supported
    input.py:30:16: error[unsupported-syntax] function that suspends and reads `limit`, which may hold another value when the function resumes is not supported yet
    input.py:35:5: error[dynamic-type] `await Plain()` has type Unknown
    input.py:35:11: error[invalid-await] `Plain` is not awaitable
    input.py:35:11: error[unsupported-syntax] `await` of anything but a coroutine, an `Awaitable` or an object with an `__await__` is not supported yet
    input.py:36:5: error[dynamic-type] `await either` has type Unknown
    input.py:36:11: error[invalid-await] `Ready | Plain` is not awaitable
    input.py:36:11: error[unsupported-syntax] `await` of anything but a coroutine, an `Awaitable` or an object with an `__await__` is not supported yet
    input.py:37:5: error[dynamic-type] `await Wrong()` has type Unknown
    input.py:37:11: error[invalid-await] `Wrong` is not awaitable
    input.py:38:5: error[dynamic-type] `await 1` has type Unknown
    input.py:38:11: error[invalid-await] `Literal[1]` is not awaitable
    input.py:38:11: error[unsupported-syntax] `await` of anything but a coroutine, an `Awaitable` or an object with an `__await__` is not supported yet
    ");
}

#[test]
fn coroutines_take_and_return_generators() {
    differential::compare(include_str!("../fixtures/coroutine_generators.py"));
}
