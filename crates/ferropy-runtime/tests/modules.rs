//! Tests for module state.

use std::thread;

use ferropy_runtime::{Global, Module};

thread_local! {
    static MODULE: Module = const { Module::new() };
    static VALUE: Global<i64> = const { Global::new() };
}

#[test]
fn modules_start_once_per_thread() {
    assert!(Module::start(&MODULE));
    assert!(!Module::start(&MODULE));
    assert!(thread::spawn(|| Module::start(&MODULE)).join().unwrap());
}

#[test]
fn globals_raise_python_errors_until_bound() {
    let error = |result: ferropy_runtime::Result<i64>| result.unwrap_err().to_string();
    assert_eq!(
        error(Global::name(&VALUE, "x")),
        "NameError: name 'x' is not defined"
    );
    assert_eq!(
        error(Global::attribute(&VALUE, "m", "x")),
        "AttributeError: module 'm' has no attribute 'x'"
    );
    assert_eq!(
        error(Global::import(&VALUE, "m", "x")),
        "ImportError: cannot import name 'x' from 'm'"
    );
    Global::store(&VALUE, 3);
    assert_eq!(Global::name(&VALUE, "x").unwrap(), 3);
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
