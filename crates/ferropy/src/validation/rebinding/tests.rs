//! Pin the gaps in ty's analysis that this module covers. A test fails once ty
//! closes its gap, and its message names the code to change.

use indoc::indoc;

use crate::testing;

const RESUMED: &str = "ty forgets a narrowed type at a `yield` or an `await`. When every test \
                       with this message fails, delete `check_resumed` and `closure::rebound`.";

#[test]
fn ty_keeps_a_narrowed_type_while_a_generator_is_suspended() {
    let read = testing::last_read(
        indoc! {"
            from collections.abc import Iterator

            def run() -> None:
                value: int | None = 1

                def items() -> Iterator[int]:
                    if value is not None:
                        yield 0
                        yield value

                values = items()
                next(values)
                value = None
                print(list(values))
        "},
        "value",
    );
    assert!(
        !read.contains("None"),
        "{RESUMED} ty gives the read the type {read}."
    );
}

#[test]
fn ty_keeps_a_narrowed_type_while_a_coroutine_is_suspended() {
    let read = testing::last_read(
        indoc! {"
            import asyncio

            state: int | None = 1

            async def clear() -> None:
                global state
                state = None

            async def show() -> None:
                if state is not None:
                    await asyncio.sleep(0)
                    print(state)

            async def run() -> None:
                await asyncio.gather(show(), clear())
        "},
        "state",
    );
    assert!(
        !read.contains("None"),
        "{RESUMED} ty gives the read the type {read}."
    );
}

#[test]
fn ty_keeps_a_narrowed_type_across_a_call_that_rebinds_the_variable() {
    let read = testing::last_read(
        indoc! {"
            state: int | None = None

            def fill() -> None:
                global state
                state = 1

            def run() -> None:
                global state
                state = None
                fill()
                print(state)
        "},
        "state",
    );
    assert_eq!(
        read, "None",
        "ty forgets the type of a variable that a call can rebind. Delete the narrowing error of \
         `check_rebound`."
    );
}

#[test]
fn ty_keeps_a_narrowed_type_across_a_call_that_rebinds_a_variable_of_another_module() {
    let source = indoc! {"
        import store

        def read() -> int | None:
            assert store.state is None
            store.fill()
            return store.state
    "};
    let store = indoc! {"
        state: int | None = None

        def fill() -> None:
            global state
            state = 1
    "};
    assert_eq!(
        testing::last_value_beside(source, &[("store.py", store)]),
        "None",
        "ty forgets the type of another module's variable that a call can rebind. Delete the \
         narrowing error of `check_outside`."
    );
}

#[test]
fn ty_shows_the_self_of_a_method_outside_it() {
    let read = testing::last_read(
        indoc! {"
            class A:
                def install(self) -> None:
                    global current
                    current = self

            class B:
                def shows(self) -> None:
                    print(current)

            current = None
        "},
        "current",
    );
    assert!(
        read.contains("Self@install"),
        "ty replaces the `Self` of a method in the type of a variable that it assigns. Delete \
         `check_self`. ty gives the read the type {read}."
    );
}
