use std::collections::BTreeSet;

use indoc::indoc;
use ruff_db::system::SystemPath;
use ruff_python_ast::PythonVersion;

use super::{Effect, Graph};
use crate::{
    analysis::{self, Purpose},
    program::Program,
    testing,
};

fn effects(source: &str) -> BTreeSet<Effect> {
    effects_from_files(&[("input.py", source)])
}

fn effects_from_files(files: &[(&str, &str)]) -> BTreeSet<Effect> {
    let dir = tempfile::tempdir().unwrap();
    testing::write(dir.path(), files);
    let path = dunce::canonicalize(dir.path().join("input.py")).unwrap();
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, Some(PythonVersion::PY314), Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "__main__", path.parent());
    let graph = Graph::analyze(&program);
    assert!(
        graph.nodes[0]
            .effects
            .iter()
            .all(|origin| !origin.range.is_empty())
    );
    graph.nodes[0]
        .effects
        .iter()
        .map(|origin| origin.effect)
        .collect()
}

#[test]
fn local_spelling_and_aliases() {
    assert!(
        effects(indoc! {"
        def ThreadPoolExecutor():
            pass
        renamed = ThreadPoolExecutor
        renamed()
    "})
        .is_empty()
    );
    let actual = effects(indoc! {"
        from concurrent.futures import ThreadPoolExecutor as Pool
        def work():
            pass
        def helper():
            executor = Pool()
            executor.submit(work)
        alias = helper
        alias()
    "});
    assert!(actual.contains(&Effect::Thread), "{actual:?}");
    assert!(!actual.contains(&Effect::Process), "{actual:?}");
    assert!(actual.contains(&Effect::Unknown));
}

#[test]
fn recursion_and_callbacks() {
    let actual = effects(indoc! {"
        import _thread
        def first():
            second()
        def second():
            first()
            _thread.start_new_thread(opaque, ())
        first()
    "});
    assert!(actual.contains(&Effect::Thread), "{actual:?}");
    assert!(actual.contains(&Effect::Unknown));
    let actual = effects(indoc! {"
        import _thread
        def callback():
            opaque()
        def invoke(fn):
            fn()
        invoke(callback)
    "});
    assert!(actual.contains(&Effect::Unknown));
}

#[test]
fn process_pool_preserves_both_effects() {
    let actual = effects(indoc! {"
        from concurrent.futures import ProcessPoolExecutor
        def work():
            pass
        pool = ProcessPoolExecutor()
        pool.submit(work)
    "});
    assert!(actual.contains(&Effect::Process), "{actual:?}");
    assert!(actual.contains(&Effect::Thread), "{actual:?}");
}

#[test]
fn suspension_and_hidden_workers() {
    let sleep = effects(indoc! {"
        import asyncio
        async def run():
            await asyncio.sleep(0)
        run()
    "});
    assert!(sleep.contains(&Effect::Suspend), "{sleep:?}");
    assert!(!sleep.contains(&Effect::Thread), "{sleep:?}");
    let worker = effects(indoc! {"
        import asyncio
        def callback():
            pass
        async def run():
            await asyncio.to_thread(callback)
        run()
    "});
    assert!(worker.contains(&Effect::Suspend), "{worker:?}");
    assert!(worker.contains(&Effect::Thread), "{worker:?}");
    let dns = effects(indoc! {"
        import asyncio
        async def run(loop: asyncio.BaseEventLoop):
            await loop.getaddrinfo('localhost', 80)
        run(opaque)
    "});
    assert!(dns.contains(&Effect::Thread), "{dns:?}");
    assert!(dns.contains(&Effect::Unknown));
}

#[test]
fn aliased_bound_method_retains_uncertainty() {
    let actual = effects(indoc! {"
        from concurrent.futures import ThreadPoolExecutor
        pool = ThreadPoolExecutor()
        submit = pool.submit
        submit(opaque)
    "});
    assert!(actual.contains(&Effect::Thread), "{actual:?}");
    assert!(actual.contains(&Effect::Process), "{actual:?}");
    assert!(actual.contains(&Effect::Unknown));
}

#[test]
fn imported_initializer_and_callback_keep_original_locations() {
    let dir = tempfile::tempdir().unwrap();
    let worker = indoc! {"
        import _thread
        def callback():
            _thread.start_new_thread(opaque, ())
        def invoke(fn):
            fn()
        invoke(callback)
    "};
    testing::write(
        dir.path(),
        &[("input.py", "import worker\n"), ("worker.py", worker)],
    );
    let path = dunce::canonicalize(dir.path().join("input.py")).unwrap();
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, Some(PythonVersion::PY314), Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "__main__", path.parent());
    let graph = Graph::analyze(&program);
    let origin = graph.nodes[0]
        .effects
        .iter()
        .find(|origin| origin.effect == Effect::Thread)
        .unwrap();
    assert_eq!(program.modules[origin.module].name, "worker");
    assert_eq!(
        &worker[origin.range],
        "_thread.start_new_thread(opaque, ())"
    );
}

#[test]
fn imports_and_opaque_calls_are_not_thread_proofs() {
    let imported = effects("import threading\n");
    assert_eq!(imported, BTreeSet::from([Effect::Unknown]));
    let opaque = effects("import math\nmath.sin(0)\n");
    assert_eq!(opaque, BTreeSet::from([Effect::Unknown]));
    let start = effects(indoc! {"
        from threading import Thread as Worker
        worker = Worker(target=opaque)
        start = worker.start
        start()
    "});
    assert!(start.contains(&Effect::Thread), "{start:?}");
    assert!(start.contains(&Effect::Unknown));
}

#[test]
fn dynamic_keys_and_variadic_annotations_remain_unknown() {
    for source in [
        "def f(*args: opaque()):\n    pass\n",
        "def f(**kwargs: opaque()):\n    pass\n",
        "values = {opaque_key: 1}\n",
    ] {
        assert!(effects(source).contains(&Effect::Unknown), "{source}");
    }
}

#[test]
fn user_stubs_cannot_acquire_standard_library_summaries() {
    let actual = effects_from_files(&[
        ("input.py", "from threading import start\nstart()\n"),
        ("threading.pyi", "def start() -> None: ...\n"),
    ]);
    assert_eq!(actual, BTreeSet::from([Effect::Unknown]));
}
