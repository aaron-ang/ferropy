use std::{collections::BTreeSet, fmt::Write as _};

use indoc::{formatdoc, indoc};
use ruff_db::system::SystemPath;
use ruff_python_ast::{PythonVersion, Stmt};
use ruff_python_trivia::textwrap;

use super::{Cause, Effect};
use crate::{
    analysis::{self, Purpose},
    program::Program,
    testing,
};

#[derive(Debug)]
struct Fact {
    effect: Effect,
    cause: Cause,
    module: String,
    source: String,
}

fn inspect(files: &[(&str, &str)], function: Option<&str>, release: &str) -> Vec<Fact> {
    let directory = tempfile::tempdir().unwrap();
    testing::write(directory.path(), files);
    let entry = dunce::canonicalize(directory.path().join("input.py")).unwrap();
    let entry = SystemPath::from_std_path(&entry).unwrap();
    let python = release.parse::<PythonVersion>().unwrap();
    let (db, file) = analysis::open(entry, Some(python), Purpose::Emit).unwrap();
    let program = Program::load(&db, file, entry, "__main__", entry.parent());
    let analysis = super::analyze(&program);
    let origins = if let Some(name) = function {
        let definition = program.modules[0]
            .parsed
            .suite()
            .iter()
            .find_map(|statement| {
                let Stmt::FunctionDef(definition) = statement else {
                    return None;
                };
                (definition.name.as_str() == name).then_some(definition)
            })
            .unwrap();
        analysis.function(0, definition).expect("indexed function")
    } else {
        analysis.module(0)
    };
    origins
        .iter()
        .map(|origin| {
            assert!(!origin.range.is_empty(), "{origin:?}");
            let module = &program.modules[origin.module];
            let filename = if origin.module == 0 {
                "input.py".to_owned()
            } else {
                format!("{}.py", module.name)
            };
            let source = files.iter().find(|(path, _)| *path == filename).unwrap().1;
            Fact {
                effect: origin.effect,
                cause: origin.cause,
                module: module.name.clone(),
                source: source[origin.range].to_owned(),
            }
        })
        .collect()
}

fn summary(source: &str, function: Option<&str>) -> Vec<Fact> {
    inspect(
        &[("input.py", source)],
        function,
        crate::DEFAULT_PYTHON_RELEASE,
    )
}

fn kinds(facts: &[Fact]) -> BTreeSet<Effect> {
    facts.iter().map(|fact| fact.effect).collect()
}

const WORKER: &str = indoc! {"
    import _thread
    def worker():
        _thread.start_new_thread(lambda: None, ())
"};

fn with_worker(body: &str) -> String {
    formatdoc! {"{WORKER}
    {body}"}
}

#[test]
fn pure_local_calls_and_shadowed_library_names_are_effect_free() {
    for source in [
        "pass\n",
        indoc! {"
            def ThreadPoolExecutor():
                pass
            renamed = ThreadPoolExecutor
            renamed()
        "},
        indoc! {"
            def inner():
                pass
            def outer():
                inner()
            outer()
        "},
    ] {
        assert!(summary(source, None).is_empty(), "{source}");
    }
}

#[test]
fn aliases_keep_the_definition_that_supplied_their_value() {
    let source = indoc! {"
        import _thread
        def action():
            _thread.start_new_thread(lambda: None, ())
        alias = action
        def action():
            pass
        alias()
    "};
    let facts = summary(source, None);
    assert!(kinds(&facts).contains(&Effect::Thread), "{facts:?}");
    let source = indoc! {"
        import _thread
        def action():
            pass
        alias = action
        def action():
            _thread.start_new_thread(lambda: None, ())
        alias()
    "};
    let facts = summary(source, None);
    assert!(!kinds(&facts).contains(&Effect::Thread), "{facts:?}");
}

#[test]
fn a_call_before_redefinition_does_not_use_final_module_bindings() {
    let source = indoc! {"
        import _thread
        def action():
            _thread.start_new_thread(lambda: None, ())
        action()
        def action():
            pass
    "};
    let facts = summary(source, None);
    assert!(kinds(&facts).contains(&Effect::Thread), "{facts:?}");
}

#[test]
fn unused_callbacks_do_not_execute_their_bodies() {
    for body in [
        indoc! {"
            def ignore(callback):
                pass
            ignore(worker)
        "},
        indoc! {"
            def ignore(callback=worker):
                pass
            ignore()
        "},
        indoc! {"
            def identity(callback):
                return callback
            saved = identity(worker)
        "},
        indoc! {"
            callbacks = [worker]
        "},
    ] {
        let source = with_worker(body);
        let facts = summary(&source, None);
        assert!(
            !kinds(&facts).contains(&Effect::Thread),
            "{source}\n{facts:?}"
        );
    }
}

#[test]
fn invoked_direct_default_and_returned_callbacks_propagate_thread_effects() {
    for (definitions, invocation) in [
        (
            indoc! {"
            def invoke(callback):
                callback()
        "},
            "invoke(worker)",
        ),
        (
            indoc! {"
            def invoke(callback=worker):
                callback()
        "},
            "invoke()",
        ),
        (
            indoc! {"
            def identity(callback):
                return callback
        "},
            "identity(worker)()",
        ),
    ] {
        let body = formatdoc! {"{definitions}
        def run():
            {invocation}
        "};
        let source = with_worker(&body);
        let facts = summary(&source, Some("run"));
        assert!(
            kinds(&facts).contains(&Effect::Thread),
            "{source}\n{facts:?}"
        );
    }
    let source = with_worker(indoc! {"
        def run():
            opaque_scheduler(worker)
    "});
    let facts = summary(&source, Some("run"));
    assert!(kinds(&facts).contains(&Effect::Unknown), "{facts:?}");
}

#[test]
fn deferred_bodies_are_not_executed_when_the_object_is_created() {
    for body in [
        indoc! {"
            async def delayed():
                worker()
            pending = delayed()
        "},
        indoc! {"
            def delayed():
                worker()
                yield 1
            pending = delayed()
        "},
        "pending = (worker() for item in [1])\n",
    ] {
        let source = with_worker(body);
        let facts = summary(&source, None);
        let effects = kinds(&facts);
        assert!(!effects.contains(&Effect::Thread), "{source}\n{facts:?}");
        assert!(!effects.contains(&Effect::Suspend), "{source}\n{facts:?}");
    }
}

#[test]
fn resuming_known_generators_propagates_their_body_effects() {
    for resume in [
        "next(delayed())\n",
        "list(delayed())\n",
        "tuple(delayed())\n",
        "sum(delayed())\n",
        indoc! {"
            for item in delayed():
                pass
        "},
    ] {
        let resume = textwrap::indent(resume, "    ");
        let body = formatdoc! {"def delayed():
            worker()
            yield 1
        def run():
        {resume}"};
        let source = with_worker(&body);
        let facts = summary(&source, Some("run"));
        assert!(
            kinds(&facts).contains(&Effect::Thread),
            "{source}\n{facts:?}"
        );
    }
    let source = with_worker(indoc! {"
        def delayed():
            worker()
            yield 1
        def run():
            pending = delayed()
    "});
    let facts = summary(&source, Some("run"));
    assert!(!kinds(&facts).contains(&Effect::Thread), "{facts:?}");
}

#[test]
fn opaque_generator_protocol_resumption_remains_unknown() {
    for resume in [
        indoc! {"
            pending = delayed()
            next(pending)
            pending.close()
        "},
        indoc! {"
            pending = delayed()
            pending.send(None)
        "},
    ] {
        let resume = textwrap::indent(resume, "    ");
        let body = formatdoc! {"def delayed():
            try:
                yield 1
            finally:
                worker()
        def run():
        {resume}"};
        let source = with_worker(&body);
        let facts = summary(&source, Some("run"));
        assert!(
            kinds(&facts).contains(&Effect::Unknown),
            "{source}\n{facts:?}"
        );
    }
}

#[test]
fn coroutine_body_suspension_is_separate_from_creation() {
    let source = indoc! {"
        async def delayed():
            await opaque()
        pending = delayed()
    "};
    let module = summary(source, None);
    assert!(!kinds(&module).contains(&Effect::Suspend), "{module:?}");
    let body = summary(source, Some("delayed"));
    assert!(kinds(&body).contains(&Effect::Suspend), "{body:?}");
    assert!(kinds(&body).contains(&Effect::Unknown), "{body:?}");
}

#[test]
fn custom_protocol_and_attribute_operations_cannot_be_silent() {
    for expression in [
        "value.attribute",
        "value[0]",
        "value[1:2]",
        "value and value",
        "1 if value else 0",
        "iter(value)",
        "next(value)",
        "value()",
        "value + value",
        "value == value",
        "not value",
        "value in value",
        "f'{value}'",
        "[*value]",
        "{value: 1}",
    ] {
        let source = formatdoc! {"
            def inspect(value: object):
                {expression}
        "};
        let facts = summary(&source, Some("inspect"));
        assert!(
            kinds(&facts).contains(&Effect::Unknown),
            "{source}\n{facts:?}"
        );
    }
    for body in [
        indoc! {"
            for item in value:
                pass
        "},
        indoc! {"
            with value:
                pass
        "},
        "value += 1\n",
        "value.attribute = 1\n",
        "value[0] = 1\n",
        "del value.attribute\n",
    ] {
        let body = textwrap::indent(body, "    ");
        let source = formatdoc! {"def inspect(value: object):
        {body}"};
        let facts = summary(&source, Some("inspect"));
        assert!(
            kinds(&facts).contains(&Effect::Unknown),
            "{source}\n{facts:?}"
        );
    }
}

#[test]
fn object_lifetime_boundaries_remain_unknown() {
    for body in [
        "value = None\n",
        "del value\n",
        "return None\n",
        "raise ValueError()\n",
        "return value\n",
    ] {
        let body = textwrap::indent(body, "    ");
        let source = formatdoc! {"def inspect(value: object):
        {body}"};
        let facts = summary(&source, Some("inspect"));
        assert!(
            kinds(&facts).contains(&Effect::Unknown),
            "{source}\n{facts:?}"
        );
    }
}

#[test]
fn recursion_propagates_effects_without_losing_the_original_call() {
    let source = indoc! {"
        import _thread
        def first():
            second()
        def second():
            first()
            _thread.start_new_thread(lambda: None, ())
        first()
    "};
    let facts = summary(source, Some("first"));
    assert!(
        facts.iter().any(|fact| fact.effect == Effect::Thread
            && fact.source == "_thread.start_new_thread(lambda: None, ())"),
        "{facts:?}"
    );
}

#[test]
fn imported_effects_keep_their_source_module_and_primitive_cause() {
    for (entry, function) in [
        (
            indoc! {"
            import worker
            worker.run()
        "},
            None,
        ),
        (
            indoc! {"
            from worker import run as spawn
            async def work():
                spawn()
        "},
            Some("work"),
        ),
    ] {
        let facts = inspect(
            &[
                ("input.py", entry),
                (
                    "worker.py",
                    indoc! {"
                import _thread
                def run():
                    _thread.start_new_thread(lambda: None, ())
            "},
                ),
            ],
            function,
            crate::DEFAULT_PYTHON_RELEASE,
        );
        assert!(
            facts.iter().any(|fact| fact.effect == Effect::Thread
                && fact.module == "worker"
                && matches!(fact.cause, Cause::Primitive(_))
                && fact.source == "_thread.start_new_thread(lambda: None, ())"),
            "{facts:?}"
        );
    }
}

#[test]
fn defaults_and_decorators_execute_during_definition() {
    for body in [
        indoc! {"
            def defined(value=worker()):
                pass
        "},
        indoc! {"
            @worker()
            def defined():
                pass
        "},
    ] {
        let facts = summary(&with_worker(body), None);
        assert!(kinds(&facts).contains(&Effect::Thread), "{facts:?}");
    }
}

#[test]
fn annotation_evaluation_obeys_the_target_release() {
    for body in [
        indoc! {"
            def defined(value: worker()):
                pass
        "},
        indoc! {"
            def defined(*args: worker()):
                pass
        "},
        indoc! {"
            def defined(**kwargs: worker()):
                pass
        "},
    ] {
        let source = with_worker(body);
        for release in crate::PYTHON_RELEASES {
            let facts = inspect(&[("input.py", &source)], None, release);
            let effects = kinds(&facts);
            let python = release.parse::<PythonVersion>().unwrap();
            if python < PythonVersion::PY314 {
                assert!(
                    effects.contains(&Effect::Thread),
                    "{release}: {source}\n{facts:?}"
                );
            } else {
                assert!(
                    !effects.contains(&Effect::Thread),
                    "{release}: {source}\n{facts:?}"
                );
            }
        }
    }
}

#[test]
fn postponed_annotations_do_not_execute_the_annotation_expression() {
    let source = formatdoc! {"
        from __future__ import annotations
        {WORKER}
        def defined(value: worker()):
            pass
    "};
    for release in crate::PYTHON_RELEASES {
        let facts = inspect(&[("input.py", &source)], None, release);
        assert!(
            !kinds(&facts).contains(&Effect::Thread),
            "{release}: {facts:?}"
        );
    }
}

#[test]
fn user_stubs_and_opaque_extensions_never_acquire_trusted_summaries() {
    for files in [
        vec![
            (
                "input.py",
                indoc! {"
                    from threading import start
                    def run():
                        start()
                "},
            ),
            ("threading.pyi", "def start() -> None: ...\n"),
        ],
        vec![(
            "input.py",
            indoc! {"
                import opaque_extension
                def run():
                    opaque_extension.start()
            "},
        )],
    ] {
        let facts = inspect(&files, Some("run"), crate::DEFAULT_PYTHON_RELEASE);
        assert!(kinds(&facts).contains(&Effect::Unknown), "{facts:?}");
        assert!(!kinds(&facts).contains(&Effect::Thread), "{facts:?}");
    }
}

#[test]
fn implicit_async_protocol_calls_remain_unknown() {
    for body in [
        indoc! {"
            async for item in value:
                pass
        "},
        indoc! {"
            async with value:
                pass
        "},
    ] {
        let body = textwrap::indent(body, "    ");
        let source = formatdoc! {"async def inspect(value: object):
        {body}"};
        let facts = summary(&source, Some("inspect"));
        assert!(
            kinds(&facts).contains(&Effect::Unknown),
            "{source}\n{facts:?}"
        );
    }
}

#[test]
fn await_resumes_a_local_coroutine_body() {
    let source = with_worker(indoc! {"
        async def delayed():
            worker()
        async def run():
            await delayed()
    "});
    let facts = summary(&source, Some("run"));
    let effects = kinds(&facts);
    assert!(effects.contains(&Effect::Suspend), "{facts:?}");
    assert!(effects.contains(&Effect::Thread), "{facts:?}");
}

#[test]
fn applying_a_local_decorator_executes_its_body() {
    let source = with_worker(indoc! {"
        def decorate(function):
            worker()
            return function
        @decorate
        def defined():
            pass
    "});
    let facts = summary(&source, None);
    assert!(kinds(&facts).contains(&Effect::Thread), "{facts:?}");
}

#[test]
fn generator_creation_evaluates_the_outer_iterator_immediately() {
    let source = with_worker("pending = (1 for item in worker())\n");
    let facts = summary(&source, None);
    assert!(kinds(&facts).contains(&Effect::Thread), "{facts:?}");
}

#[test]
fn unstarted_deferred_objects_can_close_without_running_their_bodies() {
    for body in [
        indoc! {"
            def delayed():
                try:
                    worker()
                    yield 1
                finally:
                    worker()
            pending = delayed()
            pending.close()
        "},
        indoc! {"
            async def delayed():
                worker()
            pending = delayed()
            pending.close()
        "},
    ] {
        let facts = summary(&with_worker(body), None);
        assert!(!kinds(&facts).contains(&Effect::Thread), "{facts:?}");
    }
}

#[test]
fn creating_to_thread_coroutine_does_not_submit_a_worker() {
    let source = with_worker(indoc! {"
        import asyncio
        def run():
            pending = asyncio.to_thread(worker)
    "});
    let facts = summary(&source, Some("run"));
    assert!(!kinds(&facts).contains(&Effect::Thread), "{facts:?}");
    assert!(!kinds(&facts).contains(&Effect::Suspend), "{facts:?}");
}

#[test]
fn type_alias_values_and_type_parameter_bounds_are_lazy() {
    for release in crate::PYTHON_RELEASES {
        if release.parse::<PythonVersion>().unwrap() < PythonVersion::PY312 {
            continue;
        }
        for body in [
            "type Alias = worker()\n",
            indoc! {"
                class Defined[T: worker()]:
                    pass
            "},
            indoc! {"
                def defined[T: worker()]():
                    pass
            "},
        ] {
            let source = with_worker(body);
            let facts = inspect(&[("input.py", &source)], None, release);
            assert!(
                !kinds(&facts).contains(&Effect::Thread),
                "{release}: {source}\n{facts:?}"
            );
        }
    }
}

#[test]
fn deferred_global_reads_do_not_assume_the_final_module_binding() {
    let source = indoc! {"
        import _thread
        def action():
            _thread.start_new_thread(lambda: None, ())
        def run():
            action()
        run()
        def action():
            pass
    "};
    let facts = summary(source, Some("run"));
    let effects = kinds(&facts);
    assert!(
        effects.contains(&Effect::Thread) || effects.contains(&Effect::Unknown),
        "{facts:?}"
    );
}

#[test]
fn retained_values_reach_a_fixed_point_through_loop_and_return_cycles() {
    for body in [
        indoc! {"
            def run(flag: bool):
                value = run
                while flag:
                    value = wrap(value)
            run(True)
        "},
        indoc! {"
            def run(callback, stop: bool):
                if stop:
                    return callback
                return run(wrap(callback), stop)
            run(run, False)
        "},
    ] {
        let source = formatdoc! {"
            from threading import Thread
            def wrap(callback):
                return Thread(target=callback)
            {body}
        "};
        let facts = summary(&source, Some("run"));
        assert!(kinds(&facts).contains(&Effect::Unknown), "{facts:?}");
    }
}

#[test]
fn unresolved_calls_never_look_effect_free() {
    let source = indoc! {"
        def run():
            opaque()
    "};
    let facts = summary(source, Some("run"));
    assert!(kinds(&facts).contains(&Effect::Unknown), "{facts:?}");
}

#[test]
fn unreachable_calls_do_not_introduce_thread_effects() {
    for body in [
        indoc! {"
            if False:
                worker()
        "},
        "False and worker()\n",
        "True or worker()\n",
        indoc! {"
            def run():
                return
                worker()
            run()
        "},
    ] {
        let source = with_worker(body);
        let facts = summary(&source, None);
        assert!(
            !kinds(&facts).contains(&Effect::Thread),
            "{source}\n{facts:?}"
        );
    }
}

#[test]
fn executor_effects_follow_the_receiver_not_the_inherited_stub_member() {
    for (class, expected) in [
        ("ThreadPoolExecutor", BTreeSet::from([Effect::Thread])),
        (
            "ProcessPoolExecutor",
            BTreeSet::from([Effect::Thread, Effect::Process]),
        ),
        ("Executor", BTreeSet::new()),
    ] {
        let source = formatdoc! {"
            from concurrent.futures import {class}
            def work():
                pass
            def run():
                executor = {class}()
                executor.submit(work)
        "};
        let facts = summary(&source, Some("run"));
        let actual: BTreeSet<_> = kinds(&facts)
            .into_iter()
            .filter(|effect| matches!(effect, Effect::Thread | Effect::Process))
            .collect();
        assert_eq!(actual, expected, "{class}: {facts:?}");
    }
}

#[test]
fn lambda_defaults_execute_eagerly_but_callback_bodies_do_not() {
    let eager = with_worker(indoc! {"
        def run():
            callback = lambda value=worker(): None
    "});
    let facts = summary(&eager, Some("run"));
    assert!(kinds(&facts).contains(&Effect::Thread), "{facts:?}");

    let retained = with_worker(indoc! {"
        def run():
            callback = lambda value=worker: None
    "});
    let facts = summary(&retained, Some("run"));
    assert!(!kinds(&facts).contains(&Effect::Thread), "{facts:?}");

    let invoked = with_worker(indoc! {"
        def run():
            (lambda callback: callback())(worker)
    "});
    let facts = summary(&invoked, Some("run"));
    let effects = kinds(&facts);
    assert!(effects.contains(&Effect::Thread), "{facts:?}");
}

#[test]
fn source_methods_bind_callback_arguments_for_each_descriptor_form() {
    for invocation in [
        "obj.run(worker)\n",
        "Tasks.run(obj, worker)\n",
        "obj.static(worker)\n",
        "Tasks.static(worker)\n",
        "obj.class_run(worker)\n",
        "Tasks.class_run(worker)\n",
        indoc! {"
            bound = obj.run
            bound(worker)
        "},
        "obj.run(callback=worker)\n",
        "Tasks.run(self=obj, callback=worker)\n",
        "Tasks.static(callback=worker)\n",
    ] {
        let invocation = textwrap::indent(invocation, "    ");
        let source = formatdoc! {"{WORKER}
        class Tasks:
            def run(self, callback):
                callback()
            @staticmethod
            def static(callback):
                callback()
            @classmethod
            def class_run(cls, callback):
                callback()
        def caller():
            obj = Tasks()
        {invocation}"};
        let facts = summary(&source, Some("caller"));
        assert!(
            kinds(&facts).contains(&Effect::Thread),
            "{source}\n{facts:?}"
        );
    }
}

#[test]
fn user_defined_descriptor_decorators_do_not_look_like_builtin_wrappers() {
    let source = with_worker(indoc! {"
        def staticmethod(function):
            return opaque()
        class Tasks:
            @staticmethod
            def run(callback):
                callback()
        def caller():
            Tasks.run(worker)
    "});
    let facts = summary(&source, Some("caller"));
    assert!(kinds(&facts).contains(&Effect::Unknown), "{facts:?}");
}

#[test]
fn uncalled_bodies_cannot_supply_callbacks_to_an_active_call() {
    let source = with_worker(indoc! {"
        def pure():
            pass
        def invoke(callback):
            callback()
        def unused():
            invoke(worker)
        invoke(pure)
    "});
    let module = summary(&source, None);
    assert!(!kinds(&module).contains(&Effect::Thread), "{module:?}");
    let unused = summary(&source, Some("unused"));
    assert!(kinds(&unused).contains(&Effect::Thread), "{unused:?}");
    let open = summary(&source, Some("invoke"));
    assert!(kinds(&open).contains(&Effect::Unknown), "{open:?}");
}

#[test]
fn a_generator_uses_the_callback_of_the_producer_that_was_resumed() {
    for (callback, starts_thread) in [("pure", false), ("worker", true)] {
        let body = formatdoc! {"
            def pure():
                pass
            def delayed(callback):
                callback()
                yield 1
            unused = delayed(worker)
            used = delayed({callback})
            next(used)
        "};
        let source = with_worker(&body);
        let facts = summary(&source, None);
        assert_eq!(
            kinds(&facts).contains(&Effect::Thread),
            starts_thread,
            "{source}\n{facts:?}"
        );
        let open = summary(&source, Some("delayed"));
        assert!(kinds(&open).contains(&Effect::Unknown), "{open:?}");
    }
}

#[test]
fn a_coroutine_uses_the_callback_of_the_producer_that_was_awaited() {
    for (callback, starts_thread) in [("pure", false), ("worker", true)] {
        let body = formatdoc! {"
            def pure():
                pass
            async def delayed(callback):
                callback()
            async def run():
                unused = delayed(worker)
                used = delayed({callback})
                await used
            pending = run()
        "};
        let source = with_worker(&body);
        let module = summary(&source, None);
        assert!(!kinds(&module).contains(&Effect::Thread), "{module:?}");
        let run = summary(&source, Some("run"));
        assert_eq!(
            kinds(&run).contains(&Effect::Thread),
            starts_thread,
            "{source}\n{run:?}"
        );
    }
}

#[test]
fn an_explicit_callback_overrides_the_default_without_executing_it() {
    for (invocation, starts_thread) in [("invoke(pure)", false), ("invoke()", true)] {
        let body = formatdoc! {"
            def pure():
                pass
            def invoke(callback=worker):
                callback()
            {invocation}
        "};
        let source = with_worker(&body);
        let facts = summary(&source, None);
        assert_eq!(
            kinds(&facts).contains(&Effect::Thread),
            starts_thread,
            "{source}\n{facts:?}"
        );
    }
}

#[test]
fn recursive_closure_factories_reach_a_finite_callback_summary() {
    let source = with_worker(indoc! {"
        def wrap(callback):
            def later():
                return callback()
            return later
        def cycle(callback, stop: bool):
            if stop:
                callback()
                return callback
            return cycle(wrap(callback), stop)
        cycle(worker, False)
    "});
    let facts = summary(&source, None);
    assert!(kinds(&facts).contains(&Effect::Unknown), "{facts:?}");
}

#[test]
fn returned_callbacks_keep_their_own_call_context() {
    for (callback, starts_thread) in [("pure", false), ("worker", true)] {
        let body = formatdoc! {"
            def pure():
                pass
            def identity(callback):
                return callback
            unused = identity(worker)
            used = identity({callback})
            used()
        "};
        let source = with_worker(&body);
        let facts = summary(&source, None);
        assert_eq!(
            kinds(&facts).contains(&Effect::Thread),
            starts_thread,
            "{source}\n{facts:?}"
        );
    }
}

#[test]
fn an_unused_closure_cannot_supply_the_callback_of_an_invoked_closure() {
    let source = with_worker(indoc! {"
        def pure():
            pass
        def retain(callback):
            def later():
                callback()
            return later
        unused = retain(worker)
        used = retain(pure)
        used()
    "});
    let facts = summary(&source, None);
    assert!(!kinds(&facts).contains(&Effect::Thread), "{facts:?}");
}

#[test]
fn retained_thread_targets_stay_with_the_receiver_that_was_started() {
    for (callback, starts_process) in [("pure", false), ("process_worker", true)] {
        for invocation in [
            "used.start()\n",
            indoc! {"
                action = used.start
                action()
            "},
        ] {
            let source = formatdoc! {"
                from threading import Thread
                from multiprocessing import Process
                def pure():
                    pass
                def process_worker():
                    Process().start()
                def wrap(callback):
                    return Thread(target=callback)
                unused = wrap(process_worker)
                used = wrap({callback})
                {invocation}
            "};
            let facts = summary(&source, None);
            let effects = kinds(&facts);
            assert!(effects.contains(&Effect::Thread), "{facts:?}");
            assert_eq!(
                effects.contains(&Effect::Process),
                starts_process,
                "{source}\n{facts:?}"
            );
        }
    }
}

#[test]
fn repeated_acyclic_calls_do_not_enumerate_every_simple_call_path() {
    let layers = 20;
    let mut source = indoc! {"
        def f0():
            pass
    "}
    .to_owned();
    for layer in 1..=layers {
        let previous = layer - 1;
        source.push_str(&formatdoc! {"

            def f{layer}():
                f{previous}()
                f{previous}()
        "});
    }
    writeln!(source, "f{layers}()").unwrap();
    let facts = summary(&source, None);
    assert!(facts.is_empty(), "{facts:?}");
}

#[test]
fn one_call_site_keeps_each_possible_verified_primitive_summary() {
    let source = indoc! {"
        from threading import Thread
        from multiprocessing.process import BaseProcess
        def run(flag: bool, thread: Thread, process: BaseProcess):
            if flag:
                action = thread.start
            else:
                action = process.start
            action()
    "};
    let facts = summary(source, Some("run"));
    let effects = kinds(&facts);
    assert!(effects.contains(&Effect::Thread), "{facts:?}");
    assert!(effects.contains(&Effect::Process), "{facts:?}");
}

#[test]
fn generator_expression_yields_callback_values_without_invoking_them() {
    for (invoke, starts_thread) in [("", false), ("callback()", true)] {
        let body = formatdoc! {"
            def run():
                callback = next(worker for item in (1,))
                {invoke}
        "};
        let source = with_worker(&body);
        let facts = summary(&source, Some("run"));
        assert_eq!(
            kinds(&facts).contains(&Effect::Thread),
            starts_thread,
            "{source}\n{facts:?}"
        );
    }
}

#[test]
fn opaque_summary_results_cannot_erase_user_operator_hooks() {
    for select in ["min", "max"] {
        let body = formatdoc! {"
            import builtins
            class Custom:
                def __add__(self, other):
                    worker()
                    return 0
            picked = builtins.{select}([Custom()])
            def run():
                picked + 1
        "};
        let source = with_worker(&body);
        let facts = summary(&source, Some("run"));
        assert!(
            kinds(&facts).contains(&Effect::Unknown),
            "{source}\n{facts:?}"
        );
    }
}
