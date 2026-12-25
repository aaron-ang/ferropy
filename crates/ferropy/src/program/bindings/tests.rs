use indoc::indoc;
use ruff_db::system::SystemPath;
use ruff_python_ast::PythonVersion;

use super::Binding;
use crate::analysis::{self, Purpose};
use crate::program::Program;
use crate::testing;

fn with_program(files: &[(&str, &str)], check: impl FnOnce(&Program<'_>)) {
    let directory = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(directory.path()).unwrap();
    testing::write(&root, files);
    let path = root.join(files[0].0);
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, Some(PythonVersion::PY314), Purpose::Inspect).unwrap();
    check(&Program::load(&db, file, path, "__main__", None));
}

#[test]
fn assignment_replaces_function_definition() {
    with_program(
        &[(
            "input.py",
            indoc! {"
                def value() -> int:
                    return 1
                value = 2
            "},
        )],
        |program| {
            assert!(matches!(program.binding(0, "value"), Binding::Other));
        },
    );
}

#[test]
fn resolves_entry_module_and_reexport_aliases() {
    with_program(
        &[
            ("input.py", "from facade import result\n"),
            ("facade.py", "from helper import value as result\n"),
            (
                "helper.py",
                indoc! {"
                    def value() -> int:
                        return 1
                "},
            ),
        ],
        |program| {
            let Binding::Function(module, function) = program.binding(0, "result") else {
                panic!("re-export must resolve to its defining function");
            };
            assert_eq!(program.modules[module].name, "helper");
            assert_eq!(function.name.as_str(), "value");
        },
    );
}

#[test]
fn conditional_definition_does_not_prove_availability() {
    with_program(
        &[
            (
                "input.py",
                indoc! {"
                    def flag() -> bool:
                        return False
                    if flag():
                        from helper import value
                "},
            ),
            (
                "helper.py",
                indoc! {"
                    def value() -> int:
                        return 1
                "},
            ),
        ],
        |program| {
            assert_eq!(
                program
                    .module_definitions(0, "value")
                    .unwrap()
                    .definitions()
                    .len(),
                1
            );
            assert!(matches!(program.binding(0, "value"), Binding::Block(0)));
        },
    );
}

#[test]
fn conditional_function_preserves_identity_for_runtime_guards() {
    with_program(
        &[(
            "input.py",
            indoc! {"
            def flag() -> bool:
                return False
            if flag():
                def value() -> int:
                    return 1
        "},
        )],
        |program| {
            assert!(matches!(
                program.binding(0, "value"),
                Binding::Function(0, _)
            ));
        },
    );
}

#[test]
fn conditional_deletion_does_not_prove_a_top_level_function_available() {
    with_program(
        &[(
            "input.py",
            indoc! {"
            def value() -> int:
                return 1
            def flag() -> bool:
                return False
            if flag():
                del value
        "},
        )],
        |program| {
            assert!(!matches!(
                program.binding(0, "value"),
                Binding::Function(..)
            ));
        },
    );
}

#[test]
fn later_binding_replaces_conditional_import() {
    with_program(
        &[
            (
                "input.py",
                indoc! {"
                    def flag() -> bool:
                        return True
                    if flag():
                        from other import value
                    from helper import value
                "},
            ),
            (
                "helper.py",
                indoc! {"
                    def value() -> int:
                        return 1
                "},
            ),
            (
                "other.py",
                indoc! {"
                    def value() -> int:
                        return 2
                "},
            ),
        ],
        |program| {
            let Binding::Function(module, _) = program.binding(0, "value") else {
                panic!("ty proves the final unconditional import wins");
            };
            assert_eq!(program.modules[module].name, "helper");
        },
    );
}

#[test]
fn missing_globals_do_not_resolve_to_functions() {
    with_program(&[("input.py", "value = 1\n")], |program| {
        assert!(matches!(program.binding(0, "missing"), Binding::Other));
    });
}

#[test]
fn initialization_effects_do_not_hide_later_definitions() {
    with_program(
        &[(
            "input.py",
            indoc! {"
                print('initializing')
                VALUE = 10
                def double(n: int) -> int:
                    return n * 2
            "},
        )],
        |program| {
            assert!(matches!(
                program.binding(0, "double"),
                Binding::Function(..)
            ));
        },
    );
}
