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
        main().close()
        main().send(None)
        "#},
        SNAPSHOT_RELEASE,
        "RuntimeWarning: coroutine 'fail' was never awaited\n\
         RuntimeWarning: coroutine 'Task.run' was never awaited\n\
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

            async def __aenter__(self) -> int:
                return 1

            async def run(self) -> int:
                return 1
    "}), @"
    input.py:9:1: error[unsupported-syntax] decorator on an `async` function is not supported
    input.py:14:11: error[unsupported-syntax] asynchronous generator is not supported yet
    input.py:14:26: error[unsupported-type] `AsyncIterator[int]` has type AsyncIterator[int]
    input.py:18:25: error[unsupported-syntax] `async` function that returns a generator or an `Iterable` is not supported yet
    input.py:26:18: error[unsupported-syntax] function that returns a coroutine is not supported yet
    input.py:27:12: error[unsupported-syntax] coroutine outside an `await`, an expression statement or a call of its `send`, `throw` or `close` is not supported yet
    input.py:37:15: error[unsupported-syntax] `async` method `value` is not supported yet
    input.py:40:15: error[unsupported-syntax] method `__aenter__` is not supported yet
    input.py:43:15: error[unsupported-syntax] overriding `run` of `Base` with another kind of attribute is not supported
    ");
}

#[test]
fn coroutines_that_are_values_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Awaitable, Callable, Coroutine
        from typing import Any


        async def one() -> int:
            return 1


        class Task:
            async def run(self) -> int:
                return 1


        async def parameter(coroutine: Coroutine[Any, Any, int]) -> int:
            return await coroutine


        async def awaitable(value: Awaitable[int]) -> int:
            return await value


        async def called(function: Callable[[], Coroutine[Any, Any, int]]) -> int:
            return await function()


        def keywords() -> dict[str, int]:
            return {}


        async def main(task: Task) -> None:
            stored = one()
            print(one())
            many = [one()]
            function = one
            method = task.run
            await called(task.run)
            make = lambda: one()
            if one():
                pass
            sent = one().send(None)
            one().cr_frame
            one().close(**keywords())
            one().send(*[None])
            one().throw(ValueError(), **keywords())
            values = (await one() for _ in [1])


        one()
    "}), @"
    input.py:15:18: error[unsupported-syntax] `await` of anything but an object with an `__await__` or a call of an `async` function of the program is not supported yet
    input.py:18:28: error[unsupported-type] `Awaitable[int]` has type Awaitable[int]
    input.py:19:18: error[unsupported-syntax] `await` of anything but an object with an `__await__` or a call of an `async` function of the program is not supported yet
    input.py:23:18: error[unsupported-syntax] `await` of anything but an object with an `__await__` or a call of an `async` function of the program is not supported yet
    input.py:31:5: error[unsupported-syntax] coroutine outside an `await`, an expression statement or a call of its `send`, `throw` or `close` is not supported yet
    input.py:31:14: error[unsupported-syntax] coroutine outside an `await`, an expression statement or a call of its `send`, `throw` or `close` is not supported yet
    input.py:32:11: error[unsupported-syntax] coroutine outside an `await`, an expression statement or a call of its `send`, `throw` or `close` is not supported yet
    input.py:33:12: error[unsupported-type] `[one()]` has type list[CoroutineType[Any, Any, int]]
    input.py:33:13: error[unsupported-syntax] coroutine outside an `await`, an expression statement or a call of its `send`, `throw` or `close` is not supported yet
    input.py:34:16: error[unsupported-syntax] an `async` function as a value is not supported yet
    input.py:35:14: error[unsupported-syntax] method `run` as a value is not supported yet
    input.py:36:18: error[unsupported-syntax] method `run` as a value is not supported yet
    input.py:37:20: error[unsupported-syntax] coroutine outside an `await`, an expression statement or a call of its `send`, `throw` or `close` is not supported yet
    input.py:38:8: warning[redundant-condition] Expression `one()` is always truthy (has type `CoroutineType[Any, Any, int]`)
    input.py:38:8: error[unsupported-syntax] coroutine outside an `await`, an expression statement or a call of its `send`, `throw` or `close` is not supported yet
    input.py:40:12: error[unsupported-syntax] coroutine outside an `await`, an expression statement or a call of its `send`, `throw` or `close` is not supported yet
    input.py:40:12: error[dynamic-type] `one().send(None)` has type Any
    input.py:41:5: error[unsupported-syntax] coroutine outside an `await`, an expression statement or a call of its `send`, `throw` or `close` is not supported yet
    input.py:41:5: error[unsupported-syntax] attribute access is not supported yet
    input.py:41:5: error[unsupported-syntax] expression statement other than a call, an `await` or a `yield` is not supported
    input.py:42:17: error[unsupported-syntax] `**` unpacking in a call is not supported
    input.py:43:16: error[unsupported-syntax] starred argument is not supported yet
    input.py:44:31: error[unsupported-syntax] `**` unpacking in a call is not supported
    input.py:45:14: error[unsupported-syntax] `await` in a generator expression is not supported yet
    input.py:48:1: warning[unused-coroutine] Object of type `CoroutineType[Any, Any, int]` is not awaited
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
    input.py:35:11: error[unsupported-syntax] `await` of anything but an object with an `__await__` or a call of an `async` function of the program is not supported yet
    input.py:36:5: error[dynamic-type] `await either` has type Unknown
    input.py:36:11: error[invalid-await] `Ready | Plain` is not awaitable
    input.py:36:11: error[unsupported-syntax] `await` of anything but an object with an `__await__` or a call of an `async` function of the program is not supported yet
    input.py:37:5: error[dynamic-type] `await Wrong()` has type Unknown
    input.py:37:11: error[invalid-await] `Wrong` is not awaitable
    input.py:38:5: error[dynamic-type] `await 1` has type Unknown
    input.py:38:11: error[invalid-await] `Literal[1]` is not awaitable
    input.py:38:11: error[unsupported-syntax] `await` of anything but an object with an `__await__` or a call of an `async` function of the program is not supported yet
    ");
}
