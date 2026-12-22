use indoc::indoc;

use super::{concise, support::Program};

fn effects(source: impl Into<Program>) -> String {
    concise(source)
        .lines()
        .filter(|line| line.contains(" info[execution-effects] "))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn deferred_bodies_are_not_reported_as_module_thread_creation() {
    let notes = effects(indoc! {"
        import _thread

        def callback() -> None:
            pass

        async def work() -> None:
            _thread.start_new_thread(callback, ())

        pending = work()
    "});
    assert!(
        notes.contains("the body of `work`: may start threads"),
        "{notes}"
    );
    let initializer = notes
        .lines()
        .find(|line| line.contains("initialization of `__main__`"))
        .unwrap();
    assert!(!initializer.contains("may start threads"), "{notes}");
}

#[test]
fn awaited_thread_work_reports_suspension_and_original_call() {
    let notes = effects(indoc! {"
        import asyncio

        def callback() -> None:
            pass

        async def leaf() -> None:
            await asyncio.to_thread(callback)

        async def wrapper() -> None:
            await leaf()
    "});
    for function in ["leaf", "wrapper"] {
        let line = notes
            .lines()
            .find(|line| line.contains(&format!("the body of `{function}`")))
            .unwrap_or_else(|| panic!("{notes}"));
        assert!(line.starts_with("input.py:7:"), "{notes}");
        assert!(line.contains("may start threads"), "{notes}");
        assert!(line.contains("may suspend"), "{notes}");
    }
}

#[test]
fn unknown_callback_points_to_the_call() {
    insta::assert_snapshot!(effects(indoc! {"
        def invoke(callback):
            callback()
    "}), @"input.py:2:5: info[execution-effects] Execution effects of the body of `invoke`: has unproven calls or cleanup (unresolved call); single-threaded Rust execution is not established");
}

#[test]
fn interpreter_native_functions_do_not_get_rust_policy_notes() {
    let notes = effects(indoc! {"
        import json

        def numeric(value: int) -> int:
            return value + 1

        print(numeric(2))
    "});
    assert!(!notes.contains("the body of `numeric`"), "{notes}");
}

#[test]
fn process_pool_reports_both_processes_and_management_threads() {
    let notes = effects(indoc! {"
        from concurrent.futures import ProcessPoolExecutor

        def callback() -> int:
            return 1

        async def work() -> None:
            pool = ProcessPoolExecutor()
            pool.submit(callback)
    "});
    let body = notes
        .lines()
        .find(|line| line.contains("the body of `work`"))
        .unwrap_or_else(|| panic!("{notes}"));
    assert!(body.contains("may start threads"), "{notes}");
    assert!(body.contains("may start processes"), "{notes}");
}

#[test]
fn imported_effects_keep_the_dependency_source_location() {
    let notes = effects([
        (
            "input.py",
            indoc! {"
                from worker import spawn

                async def work() -> None:
                    spawn()
            "},
        ),
        (
            "worker.py",
            indoc! {"
                import _thread

                def spawn() -> None:
                    _thread.start_new_thread(lambda: None, ())
            "},
        ),
    ]);
    let body = notes
        .lines()
        .find(|line| line.contains("the body of `work`"))
        .unwrap_or_else(|| panic!("{notes}"));
    assert!(body.starts_with("worker.py:4:"), "{notes}");
    assert!(body.contains("may start threads"), "{notes}");
}
