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

#[test]
fn module_loaded_tracks_running_and_done() {
    thread_local! {
        static LOADED: Module = const { Module::new() };
    }
    assert!(!Module::loaded(&LOADED));
    assert!(Module::start(&LOADED));
    assert!(Module::loaded(&LOADED));
    Module::finish(&LOADED);
    assert!(Module::loaded(&LOADED));
    Module::fail(&LOADED);
    assert!(!Module::loaded(&LOADED));
}

#[test]
fn lazy_global_resolves_once_on_first_read() {
    thread_local! {
        static LAZY: Global<i64> = const { Global::new() };
        static CALLS: RefCell<usize> = const { RefCell::new(0) };
    }
    Global::store_lazy(&LAZY, || {
        CALLS.with_borrow_mut(|count| *count += 1);
        Ok(42)
    });
    assert_eq!(CALLS.with_borrow(|count| *count), 0);
    assert_eq!(Global::try_bound(&LAZY), None);
    assert_eq!(CALLS.with_borrow(|count| *count), 0);
    assert_eq!(Global::name(&LAZY, "x").unwrap(), 42);
    assert_eq!(CALLS.with_borrow(|count| *count), 1);
    assert_eq!(Global::try_bound(&LAZY), Some(42));
    assert_eq!(Global::name(&LAZY, "x").unwrap(), 42);
    assert_eq!(CALLS.with_borrow(|count| *count), 1);
}

#[test]
fn lazy_global_retries_after_resolver_error() {
    thread_local! {
        static RETRY: Global<i64> = const { Global::new() };
        static MISSING: Global<i64> = const { Global::new() };
        static ATTEMPTS: RefCell<usize> = const { RefCell::new(0) };
    }
    Global::store_lazy(&RETRY, || {
        let attempt = ATTEMPTS.with_borrow_mut(|count| {
            *count += 1;
            *count
        });
        if attempt == 1 {
            Global::import(&MISSING, "m", "x")
        } else {
            Ok(7)
        }
    });
    assert_eq!(
        Global::name(&RETRY, "x").unwrap_err().kind(),
        ExceptionKind::ImportError
    );
    assert_eq!(Global::name(&RETRY, "x").unwrap(), 7);
    assert_eq!(ATTEMPTS.with_borrow(|count| *count), 2);
}

#[test]
fn lazy_global_overwritten_or_deleted_never_runs() {
    thread_local! {
        static OVERWRITTEN: Global<i64> = const { Global::new() };
        static DELETED: Global<i64> = const { Global::new() };
        static RAN: RefCell<bool> = const { RefCell::new(false) };
    }
    Global::store_lazy(&OVERWRITTEN, || {
        RAN.with_borrow_mut(|ran| *ran = true);
        Ok(1)
    });
    Global::store(&OVERWRITTEN, 99);
    assert_eq!(Global::name(&OVERWRITTEN, "x").unwrap(), 99);

    Global::store_lazy(&DELETED, || {
        RAN.with_borrow_mut(|ran| *ran = true);
        Ok(2)
    });
    Global::delete(&DELETED, "y").unwrap();
    assert_eq!(
        Global::delete(&DELETED, "y").unwrap_err().kind(),
        ExceptionKind::NameError
    );
    assert_eq!(
        Global::name(&DELETED, "y").unwrap_err().kind(),
        ExceptionKind::NameError
    );
    assert!(!RAN.with_borrow(|ran| *ran));
}
