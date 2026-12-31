use indoc::indoc;

use crate::differential;
use crate::support::SNAPSHOT_RELEASE;

#[test]
fn tasks_run_in_turns() {
    differential::compare(include_str!("../fixtures/asyncio_tasks.py"));
}

#[test]
fn imported_functions_and_awaitable_objects() {
    differential::compare(include_str!("../fixtures/asyncio_values.py"));
}

#[test]
fn tasks_in_containers_attributes_and_annotations() {
    differential::compare(include_str!("../fixtures/asyncio_containers.py"));
}

#[test]
fn tasks_in_expressions_and_patterns() {
    differential::compare(include_str!("../fixtures/asyncio_operands.py"));
}

#[test]
fn functions_that_run_a_loop_or_start_a_task() {
    differential::compare(include_str!("../fixtures/asyncio_functions.py"));
}

#[test]
fn cancellation_reaches_what_a_task_awaits() {
    differential::compare(include_str!("../fixtures/asyncio_cancellation.py"));
}

#[test]
fn cancellation_of_tasks_that_wait_for_each_other() {
    differential::compare(include_str!("../fixtures/asyncio_cancelled_cycles.py"));
}

#[test]
fn cancellation_after_the_loop_has_ended() {
    differential::compare(include_str!("../fixtures/asyncio_cancelled_after_run.py"));
}

#[test]
fn futures_that_a_sleep_suspends_with() {
    differential::compare(include_str!("../fixtures/asyncio_abandoned_sleep.py"));
}

#[test]
fn a_loop_closes_only_the_generators_that_start_in_it() {
    differential::compare(include_str!("../fixtures/asyncio_generator_loops.py"));
}

#[test]
fn results_of_tasks_that_are_done() {
    differential::compare(include_str!("../fixtures/asyncio_results.py"));
}

#[test]
fn asyncio_exceptions_are_classes() {
    differential::compare(include_str!("../fixtures/asyncio_exceptions.py"));
}

#[test]
fn a_run_cleans_up_what_the_main_coroutine_leaves() {
    differential::compare(include_str!("../fixtures/asyncio_shutdown.py"));
}

#[test]
fn generators_read_what_later_arguments_change() {
    differential::compare(include_str!("../fixtures/asyncio_later_arguments.py"));
}

#[test]
fn rejects_consumed_generators_that_read_what_an_awaited_argument_assigns() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        import asyncio


        async def double(value: int) -> int:
            return value * 2


        async def main() -> None:
            x = 1
            print(sum((x for _ in range(2)), await double(x := 3)))
            print(max((x for _ in range(2)), default=await double(x := 4)))


        asyncio.run(main())
    "}), @"
    input.py:10:16: error[unsupported-syntax] generator expression that reads `x`, which a later argument assigns is not supported yet
    input.py:11:16: error[unsupported-syntax] generator expression that reads `x`, which a later argument assigns is not supported yet
    ");
}

#[test]
fn asyncio_through_other_modules() {
    differential::compare([
        (
            "main.py",
            indoc! {"
            import asyncio as aio

            import tools
            from tools import Cancelled, pause


            async def main() -> None:
                task = tools.start(3)
                await pause(0)
                task.cancel()
                try:
                    await task
                except Cancelled:
                    print('cancelled')
                except tools.asyncio.InvalidStateError:
                    print('wrong')


            aio.run(main())
            "},
        ),
        (
            "tools.py",
            indoc! {"
            import asyncio
            from asyncio import CancelledError as Cancelled
            from asyncio import Task
            from asyncio import sleep as pause


            async def wait(delay: float) -> None:
                await pause(delay)


            def start(delay: float) -> Task[None]:
                return asyncio.create_task(wait(delay))
            "},
        ),
    ]);
}

#[test]
fn exceptions_that_nothing_takes_are_reported() {
    differential::native_stderr(
        indoc! {r#"
        import asyncio


        async def fail(message: str) -> None:
            raise ValueError(message)


        async def fail_late() -> None:
            try:
                await asyncio.sleep(10)
            finally:
                raise ValueError("late")


        async def main() -> None:
            asyncio.create_task(fail("dropped"))
            asyncio.create_task(fail_late())
            seen = asyncio.create_task(fail("seen"))
            print(asyncio.create_task(asyncio.sleep(0)))
            await asyncio.sleep(0)
            seen.cancel()
            asyncio.sleep(1)
            raise ValueError("main")


        asyncio.run(main())
        "#},
        SNAPSHOT_RELEASE,
        "Task exception was never retrieved\n\
         ValueError: dropped\n\
         RuntimeWarning: coroutine 'sleep' was never awaited\n\
         unhandled exception during asyncio.run() shutdown\n\
         ValueError: late\n\
         ValueError: main\n",
    );
}

#[test]
fn unsupported_uses_of_asyncio_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        import asyncio
        from asyncio import Queue, sleep


        async def one() -> int:
            return 1


        class Ready:
            def __await__(self):
                yield


        async def main() -> None:
            task = asyncio.create_task(one())
            both = await asyncio.gather(one(), one())
            held = asyncio.gather(one(), task)
            listed = asyncio.gather(*[one(), one()])
            print(await asyncio.gather(one()))
            async with asyncio.timeout(1):
                pass
            queue = asyncio.Queue()
            wait = sleep
            starts = [asyncio.create_task]
            cancel = task.cancel
            task.add_done_callback(print)
            print(task.get_name(), asyncio.Task, isinstance(task, asyncio.Future))
            asyncio.create_task(one(), name="named")
            await asyncio.sleep(delay=1)
            asyncio.Task(one())


        asyncio.run(main(), debug=True)
        asyncio.sleep = None
    "#}), @"
    input.py:2:21: error[unsupported-syntax] `asyncio.Queue` is not supported yet
    input.py:10:9: error[missing-annotation] unannotated return for `__await__`
    input.py:16:18: error[unsupported-syntax] result of `asyncio.gather` that is not unpacked at once by an assignment or a `for` is not supported yet
    input.py:17:12: error[unsupported-syntax] call of `asyncio.gather` with a fixed number of awaitables outside an `await` is not supported yet
    input.py:18:14: error[unsupported-syntax] call of `asyncio.gather` with a fixed number of awaitables outside an `await` is not supported yet
    input.py:19:17: error[unsupported-syntax] result of `asyncio.gather` that is not unpacked at once by an assignment or a `for` is not supported yet
    input.py:20:16: error[unsupported-syntax] `asyncio.timeout` is not supported yet
    input.py:20:16: error[unsupported-syntax] a `with` statement over a value that is not an object of the program's classes is not supported
    input.py:22:13: error[unsupported-syntax] `asyncio.Queue` is not supported yet
    input.py:22:13: error[unsupported-type] `asyncio.Queue()` has type Queue[Unknown]
    input.py:23:12: error[unsupported-operation] `sleep` as a value is not supported
    input.py:24:15: error[unsupported-operation] `create_task` as a value is not supported
    input.py:25:14: error[unsupported-syntax] attribute access is not supported yet
    input.py:26:5: error[unsupported-operation] this call of method `add_done_callback` of a future is not supported
    input.py:27:11: error[unsupported-operation] this call of method `get_name` of a future is not supported
    input.py:27:28: error[unsupported-syntax] `asyncio.Task` as a value is not supported yet
    input.py:27:59: error[unsupported-syntax] `isinstance` with a value other than a class or a tuple is not supported yet
    input.py:28:32: error[unsupported-syntax] keyword argument is not supported yet
    input.py:29:25: error[unsupported-syntax] keyword argument is not supported yet
    input.py:30:5: error[unsupported-syntax] `asyncio.Task` as a value is not supported yet
    input.py:33:21: error[unsupported-syntax] keyword argument is not supported yet
    input.py:34:1: error[invalid-assignment] Object of type `None` is not assignable to attribute `sleep` of type `Overload[(delay: float) -> CoroutineType[Any, Any, None], [_T](delay: float, result: _T) -> CoroutineType[Any, Any, _T]]`
    input.py:34:1: error[unsupported-syntax] assigning to another module's attribute is not supported
    ");
}

#[test]
fn asyncio_passes_generators() {
    differential::compare(include_str!("../fixtures/asyncio_generators.py"));
}
