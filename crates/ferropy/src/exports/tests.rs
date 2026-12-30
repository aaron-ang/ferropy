use indoc::indoc;
use ruff_db::system::SystemPath;
use ruff_python_ast::Stmt;

use super::{Selection, selected, selected_class};
use crate::analysis::{self, Purpose};
use crate::program::Program;
use crate::testing;

fn with_program<T>(source: &str, other: &[(&str, &str)], inspect: impl FnOnce(&Program) -> T) -> T {
    let dir = tempfile::tempdir().unwrap();
    testing::write(dir.path(), other);
    testing::write(dir.path(), &[("input.py", source)]);
    let path = dir.path().join("input.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "__main__", None);
    inspect(&program)
}

fn names(source: &str, other: &[(&str, &str)]) -> Vec<String> {
    with_program(source, other, |program| {
        program.modules[0]
            .parsed
            .suite()
            .iter()
            .filter_map(|stmt| {
                let Stmt::FunctionDef(def) = stmt else {
                    return None;
                };
                selected(program, def).then(|| def.name.to_string())
            })
            .collect()
    })
}

#[test]
fn names_without_an_underscore_are_exported() {
    assert_eq!(
        names(
            indoc! {"
                def visible() -> int:
                    return 1
                def _private() -> int:
                    return 2
            "},
            &[]
        ),
        ["visible"]
    );
    assert_eq!(
        names(
            indoc! {"
                from ferropy import native
                @native
                def _private() -> int:
                    return 1
                def visible() -> int:
                    return 2
            "},
            &[]
        ),
        ["visible"]
    );
}

fn class_names(source: &str) -> Vec<String> {
    with_program(source, &[], |program| {
        program.modules[0]
            .parsed
            .suite()
            .iter()
            .filter_map(|stmt| {
                let Stmt::ClassDef(class) = stmt else {
                    return None;
                };
                selected_class(program, class).then(|| class.name.to_string())
            })
            .collect()
    })
}

#[test]
fn classes_follow_the_function_defaults() {
    let source = indoc! {"
        class Public:
            pass
        class _Private:
            pass
    "};
    assert_eq!(class_names(source), ["Public"]);
}

fn imported(source: &str, other: &[(&str, &str)]) -> Vec<String> {
    with_program(source, other, super::public_imports)
}

const HELPERS: &str =
    "def a() -> int:\n    return 1\ndef b() -> int:\n    return 2\n_p = 3\nK = 4\n";

#[test]
fn imports_of_functions_are_public_by_their_bound_name() {
    let other = [("helpers.py", HELPERS)];
    assert_eq!(
        imported("from helpers import *\nfrom helpers import a\n", &other),
        ["a", "b"]
    );
    let source = indoc! {"
        try:
            from helpers import a
        except ImportError:
            a = None
    "};
    assert_eq!(imported(source, &other), ["a"]);
    assert_eq!(
        imported("from helpers import a as renamed\n", &other),
        ["renamed"]
    );
}

#[test]
fn reexports_follow_a_chain_of_imports() {
    let other = [
        ("helpers.py", HELPERS),
        ("middle.py", "from helpers import a\n"),
    ];
    assert_eq!(imported("from middle import a\n", &other), ["a"]);
}

#[test]
fn underscore_and_constant_names_are_not_public() {
    let other = [("helpers.py", HELPERS)];
    assert_eq!(
        imported("from helpers import _p\n", &other),
        Vec::<String>::new()
    );
    assert_eq!(
        imported("from helpers import K\n", &other),
        Vec::<String>::new()
    );
}

#[test]
fn import_cycles_terminate_without_a_public_name() {
    let other = [("a.py", "from b import f\n"), ("b.py", "from a import f\n")];
    assert_eq!(imported("from a import f\n", &other), Vec::<String>::new());
}

#[test]
fn dunder_all_selects_the_names_it_lists() {
    let source = indoc! {"
        from helpers import a, b
        __all__ = ['visible', '_listed', 'b']
        def visible() -> int:
            return 1
        def hidden() -> int:
            return 2
        def _listed() -> int:
            return 3
    "};
    let other = [("helpers.py", HELPERS)];
    assert_eq!(names(source, &other), ["visible", "_listed"]);
    assert_eq!(imported(source, &other), ["b"]);
}

#[test]
fn a_computed_dunder_all_selects_nothing() {
    let source = indoc! {"
        def first() -> int:
            return 1
        def second() -> int:
            return 2
        __all__ = ['first']
        __all__ += ['second']
    "};
    with_program(source, &[], |program| {
        let Selection::Computed(range) = program.exports else {
            panic!("the selection is not computed");
        };
        assert_eq!(&source[range], "__all__");
    });
    assert_eq!(names(source, &[]), Vec::<String>::new());
}

#[test]
fn a_read_of_a_literal_dunder_all_selects_nothing() {
    let source = indoc! {"
        __all__ = ['first']
        def first() -> int:
            return 1
        print(__all__)
    "};
    with_program(source, &[], |program| {
        assert!(matches!(program.exports, Selection::Computed(_)));
    });
}
