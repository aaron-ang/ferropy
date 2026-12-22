use ruff_python_ast::PythonVersion;

use super::{Argument, Callback, Effect, Invocation, Phase, ResultKind, Summary};

pub(super) const MODULES: &[&str] = &[
    "_thread",
    "threading",
    "concurrent.futures.thread",
    "concurrent.futures.process",
    "concurrent.futures._base",
    "asyncio.threads",
    "asyncio.tasks",
    "asyncio.base_events",
    "multiprocessing.process",
    "builtins",
];

const TARGET: &[Argument] = &[Argument::Parameter {
    position: 1,
    name: "target",
}];
const INITIALIZER: &[Argument] = &[Argument::Parameter {
    position: 2,
    name: "initializer",
}];
const START: &[Callback] = &[scheduled(Argument::Position(0))];
const RECEIVER: &[Callback] = &[scheduled(Argument::Receiver)];
const SUBMIT: &[Callback] = &[
    scheduled(Argument::Position(0)),
    scheduled(Argument::Receiver),
];
const MAP: &[Callback] = &[
    scheduled(Argument::Parameter {
        position: 0,
        name: "fn",
    }),
    scheduled(Argument::Receiver),
];
const EXECUTOR: &[Callback] = &[scheduled(Argument::Parameter {
    position: 1,
    name: "func",
})];
const KEY: &[Callback] = &[Callback {
    argument: Argument::Keyword("key"),
    phase: Phase::Immediate,
    invocation: Invocation::Direct,
}];

const fn scheduled(argument: Argument) -> Callback {
    Callback {
        argument,
        phase: Phase::Immediate,
        invocation: Invocation::Scheduled,
    }
}

const fn summary(effects: &'static [Effect]) -> Summary {
    Summary {
        phase: Phase::Immediate,
        effects,
        callbacks: &[],
        retains: &[],
        result: ResultKind::Unknown,
        complete: false,
    }
}

pub(super) fn lookup(module: &str, member: &str, version: PythonVersion) -> Option<Summary> {
    let value = match (module, member) {
        ("_thread", "start_new_thread" | "start_new") => Summary {
            callbacks: START,
            result: ResultKind::Plain,
            complete: true,
            ..summary(&[Effect::Thread])
        },
        ("_thread", "start_joinable_thread") if version >= PythonVersion::PY313 => Summary {
            callbacks: START,
            complete: true,
            ..summary(&[Effect::Thread])
        },
        ("threading", "Thread") | ("multiprocessing.process", "BaseProcess") => Summary {
            retains: TARGET,
            result: ResultKind::Retained,
            ..summary(&[])
        },
        ("concurrent.futures._base", "Executor") => Summary {
            result: ResultKind::Retained,
            ..summary(&[])
        },
        ("concurrent.futures._base", "Executor.submit" | "Executor.map") => Summary {
            result: ResultKind::Unknown,
            ..summary(&[])
        },
        ("threading", "Thread.__init__")
        | ("multiprocessing.process", "BaseProcess.__init__")
        | ("concurrent.futures.thread", "ThreadPoolExecutor.__init__") => Summary {
            result: ResultKind::Plain,
            ..summary(&[])
        },
        ("concurrent.futures.process", "ProcessPoolExecutor.__init__") => Summary {
            result: ResultKind::Plain,
            ..summary(&[Effect::Process])
        },
        ("threading", "Thread.start") => Summary {
            callbacks: RECEIVER,
            result: ResultKind::Plain,
            ..summary(&[Effect::Thread])
        },
        ("multiprocessing.process", "BaseProcess.start") => Summary {
            callbacks: RECEIVER,
            result: ResultKind::Plain,
            ..summary(&[Effect::Process])
        },
        ("concurrent.futures.thread", "ThreadPoolExecutor") => Summary {
            retains: INITIALIZER,
            result: ResultKind::Retained,
            ..summary(&[])
        },
        ("concurrent.futures.process", "ProcessPoolExecutor") => Summary {
            retains: INITIALIZER,
            result: ResultKind::Retained,
            ..summary(&[Effect::Process])
        },
        ("concurrent.futures.thread", "ThreadPoolExecutor.submit") => Summary {
            callbacks: SUBMIT,
            ..summary(&[Effect::Thread])
        },
        ("concurrent.futures.process", "ProcessPoolExecutor.submit") => Summary {
            callbacks: SUBMIT,
            ..summary(&[Effect::Thread, Effect::Process])
        },
        ("concurrent.futures.thread", "ThreadPoolExecutor.map") => Summary {
            callbacks: MAP,
            result: ResultKind::Unknown,
            ..summary(&[Effect::Thread])
        },
        ("concurrent.futures.process", "ProcessPoolExecutor.map") => Summary {
            callbacks: MAP,
            result: ResultKind::Unknown,
            ..summary(&[Effect::Thread, Effect::Process])
        },
        ("asyncio.base_events", "BaseEventLoop.run_in_executor") => Summary {
            callbacks: EXECUTOR,
            ..summary(&[Effect::Thread, Effect::Process])
        },
        ("builtins", "sorted" | "min" | "max") => Summary {
            callbacks: KEY,
            ..summary(&[])
        },
        _ => return asynchronous(module, member),
    };
    Some(value)
}

fn asynchronous(module: &str, member: &str) -> Option<Summary> {
    let value = match (module, member) {
        ("asyncio.threads", "to_thread") => Summary {
            callbacks: START,
            ..summary(&[Effect::Thread, Effect::Suspend])
        },
        ("asyncio.tasks", "sleep") => summary(&[Effect::Suspend]),
        ("asyncio.base_events", "BaseEventLoop.getaddrinfo" | "BaseEventLoop.getnameinfo") => {
            summary(&[Effect::Thread, Effect::Suspend])
        }
        _ => return None,
    };
    Some(Summary {
        phase: Phase::Awaited,
        result: ResultKind::Deferred(Phase::Awaited),
        ..value
    })
}
