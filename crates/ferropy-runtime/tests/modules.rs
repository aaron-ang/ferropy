use std::thread;

use ferropy_runtime::{Global, Module, Owner, Python};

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
        error(Global::import(&VALUE, "m", "x", "/src/m.py")),
        "ImportError: cannot import name 'x' from 'm' (/src/m.py)"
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
fn shadowing_hint_quotes_paths_only_for_import_errors() {
    assert!(Module::start(&MODULE));
    let path = r"C:\src\a.py";
    let import = Module::import(&MODULE, &VALUE, "a", "x", path, Python::V3_13).unwrap_err();
    let attribute = Module::attribute(&MODULE, &VALUE, "a", "x", path, Python::V3_13).unwrap_err();
    assert!(
        import.to_string().contains(r"renaming 'C:\\src\\a.py'"),
        "{import}"
    );
    assert!(
        attribute.to_string().contains(r"renaming 'C:\src\a.py'"),
        "{attribute}"
    );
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
    assert_eq!(
        Global::name(&CLEARED, "x").unwrap_err().to_string(),
        "NameError: name 'x' is not defined"
    );
}

#[test]
fn only_the_first_thread_enters_a_library() {
    static OWNER: Owner = Owner::new();
    assert!(OWNER.enter().is_ok());
    assert!(OWNER.enter().is_ok());
    let other = thread::spawn(|| OWNER.enter()).join().unwrap();
    assert!(other.unwrap_err().to_string().starts_with("RuntimeError: "));
}
