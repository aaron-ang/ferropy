use std::{cell::RefCell, mem, thread};

use ferropy_runtime::{Error, ExceptionKind, Global, Module, Owner};

thread_local! {
    static MODULE: Module = const { Module::new() };
    static FAILED: Module = const { Module::new() };
    static VALUE: Global<i64> = const { Global::new() };
    static CLEARED: Global<i64> = const { Global::new() };
}

#[test]
fn modules_start_once_per_thread() {
    assert!(Module::start(&MODULE));
    assert!(!Module::start(&MODULE));
    assert!(thread::spawn(|| Module::start(&MODULE)).join().unwrap());
}

#[test]
fn globals_raise_python_errors_until_bound() {
    let error = |result: ferropy_runtime::Result<i64>| {
        let error = result.unwrap_err();
        (error.kind(), error.message())
    };
    assert_eq!(
        error(Global::name(&VALUE, "x")),
        (ExceptionKind::NameError, "name 'x' is not defined".into())
    );
    assert_eq!(
        error(Global::attribute(&VALUE, "m", "x")),
        (
            ExceptionKind::AttributeError,
            "module 'm' has no attribute 'x'".into()
        )
    );
    assert_eq!(
        error(Global::import(&VALUE, "m", "x")),
        (
            ExceptionKind::ImportError,
            "cannot import name 'x' from 'm'".into()
        )
    );
    Global::store(&VALUE, 3);
    assert_eq!(Global::name(&VALUE, "x").unwrap(), 3);
    assert_eq!(Global::get(&VALUE), 3);
}

#[test]
fn reentrant_import_observes_the_running_module() {
    assert!(Module::start(&MODULE));
    assert!(!Module::start(&MODULE));
    assert!(Module::running(&MODULE));
    Module::finish(&MODULE);
    assert!(!Module::running(&MODULE));
    assert!(!Module::start(&MODULE));
}

#[test]
fn a_failed_module_starts_again() {
    assert!(Module::start(&FAILED));
    Module::fail(&FAILED);
    assert!(Module::start(&FAILED));
    assert!(!Module::start(&FAILED));
}

#[test]
fn cleared_globals_are_unbound() {
    Global::store(&CLEARED, 1);
    Global::clear(&CLEARED);
    let error = Global::name(&CLEARED, "x").unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (ExceptionKind::NameError, "name 'x' is not defined")
    );
}

#[test]
fn a_replaced_value_drops_after_the_access_ends() {
    #[derive(Clone)]
    struct Reader;

    thread_local! {
        static READER: Global<Reader> = const { Global::new() };
        static BOUND: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    }

    impl Drop for Reader {
        fn drop(&mut self) {
            let bound = Global::name(&READER, "x").map(mem::forget).is_ok();
            BOUND.with_borrow_mut(|reads| reads.push(bound));
        }
    }

    Global::store(&READER, Reader);
    Global::store(&READER, Reader);
    Global::clear(&READER);
    assert_eq!(BOUND.take(), [true, false]);
}

#[test]
fn only_the_first_thread_enters_a_library() {
    static OWNER: Owner = Owner::new();
    assert!(OWNER.enter().is_ok());
    assert!(OWNER.enter().is_ok());
    let other = thread::spawn(|| OWNER.enter().map_err(Error::from))
        .join()
        .unwrap();
    assert_eq!(other.unwrap_err().kind(), ExceptionKind::RuntimeError);
}
