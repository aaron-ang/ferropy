use indoc::{formatdoc, indoc};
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
fn aliases_select_only_explicit_functions() {
    for import in [
        "import ferropy",
        "import ferropy as f",
        "from ferropy import export",
        "from ferropy import export as e",
    ] {
        let decorator = match import {
            "import ferropy" => "ferropy.export",
            "import ferropy as f" => "f.export",
            "from ferropy import export" => "export",
            _ => "e",
        };
        let source = formatdoc! {"
            {import}
            def helper() -> int:
                return 1
            @{decorator}
            def _chosen() -> int:
                return helper()
        "};
        assert_eq!(names(&source, &[]), ["_chosen"]);
    }
}

#[test]
fn type_only_imports_do_not_supply_markers() {
    for (import, decorator) in [
        ("from ferropy import export", "export"),
        ("from ferropy import export as mark", "mark"),
        ("import ferropy as compiler", "compiler.export"),
        ("from helper import mark", "mark"),
        ("import helper", "helper.mark"),
    ] {
        let source = formatdoc! {"
            from typing import TYPE_CHECKING
            if TYPE_CHECKING:
                {import}
            @{decorator}
            def _chosen() -> int:
                return 1
        "};
        assert_eq!(
            names(
                &source,
                &[("helper.py", "from ferropy import export as mark\n")]
            ),
            Vec::<String>::new()
        );
    }
}

#[test]
fn type_only_reexports_do_not_supply_markers() {
    for (import, decorator) in [
        ("from helper import mark", "mark"),
        ("import helper", "helper.mark"),
        ("from helper import compiler", "compiler.export"),
    ] {
        let source = formatdoc! {"
            {import}
            @{decorator}
            def _chosen() -> int:
                return 1
        "};
        let helper = indoc! {"
            from typing import TYPE_CHECKING
            if TYPE_CHECKING:
                from ferropy import export as mark
                import ferropy as compiler
        "};
        assert_eq!(
            names(&source, &[("helper.py", helper)]),
            Vec::<String>::new()
        );
    }
}

#[test]
fn computed_type_only_markers_are_not_erased() {
    for decorator in ["(export,)[0]", "export if True else export", "alias"] {
        let source = formatdoc! {"
            from typing import TYPE_CHECKING
            if TYPE_CHECKING:
                from ferropy import export
            alias = (export,)[0]
            @{decorator}
            def _chosen() -> int:
                return 1
        "};
        assert_eq!(names(&source, &[]), Vec::<String>::new());
    }
}

#[test]
fn undecorated_and_shadowed_names_keep_legacy_exports() {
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
                def export(x):
                    return x
                @export
                def _private() -> int:
                    return 1
                def visible() -> int:
                    return 2
            "},
            &[]
        ),
        ["export", "visible"]
    );
}

#[test]
fn local_package_does_not_impersonate_the_marker() {
    let source = indoc! {"
        import ferropy
        @ferropy.export
        def _private() -> int:
            return 1
        def visible() -> int:
            return 2
    "};
    assert_eq!(
        names(
            source,
            &[(
                "ferropy.py",
                indoc! {"
                    def export(x):
                        return x
                "}
            )]
        ),
        ["visible"]
    );
}

#[test]
fn reexports_resolve_to_the_original_marker() {
    assert_eq!(
        names(
            indoc! {"
                from markers import mark
                @mark
                def _chosen() -> int:
                    return 1
                def hidden() -> int:
                    return 2
            "},
            &[("markers.py", "from ferropy import export as mark\n")],
        ),
        ["_chosen"]
    );
}

#[test]
fn local_package_and_reexports_do_not_impersonate_the_marker() {
    assert_eq!(
        names(
            indoc! {"
                from markers import mark
                @mark
                def _private() -> int:
                    return 1
                def visible() -> int:
                    return 2
            "},
            &[
                ("markers.py", "from ferropy import export as mark\n"),
                (
                    "ferropy/__init__.py",
                    indoc! {"
                        def export(x):
                            return x
                    "}
                ),
            ],
        ),
        ["visible"]
    );
}

#[test]
fn reexported_module_alias_resolves_to_the_original_marker() {
    assert_eq!(
        names(
            indoc! {"
                from markers import api
                @api.export
                def _chosen() -> int:
                    return 1
                def hidden() -> int:
                    return 2
            "},
            &[("markers.py", "import ferropy as api\n")],
        ),
        ["_chosen"]
    );
}

#[test]
fn reassigned_import_alias_does_not_select_exports() {
    assert_eq!(
        names(
            indoc! {"
                from ferropy import export as mark
                def identity(function):
                    return function
                mark = identity
                @mark
                def _private() -> int:
                    return 1
                def visible() -> int:
                    return 2
            "},
            &[],
        ),
        ["identity", "visible"]
    );
}

#[test]
fn decorator_preserves_the_annotated_signature() {
    with_program(
        indoc! {"
            from typing import assert_type
            from ferropy import export

            @export
            def greet(name: str) -> str:
                return name

            assert_type(greet('Ada'), str)
            greet(1)
        "},
        &[],
        |program| {
            let model = &program.modules[0].model;
            let diagnostics = model.db().check_file(model.file());
            let rules = diagnostics
                .iter()
                .map(|diagnostic| diagnostic.id().to_string())
                .collect::<Vec<_>>();
            assert_eq!(rules, ["invalid-argument-type"]);
        },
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
fn class_markers_select_among_stacked_decorators() {
    let source = indoc! {"
        from dataclasses import dataclass
        from ferropy import export
        @export
        @dataclass
        class Point:
            x: int
        @dataclass
        @export
        class Pair:
            x: int
        class Hidden:
            pass
    "};
    assert_eq!(class_names(source), ["Point", "Pair"]);
}

#[test]
fn unmarked_classes_follow_the_function_defaults() {
    let source = indoc! {"
        from ferropy import export
        class Public:
            pass
        class _Private:
            pass
    "};
    assert_eq!(class_names(source), ["Public"]);
    let source = indoc! {"
        from ferropy import export
        class Hidden:
            pass
        @export
        def chosen() -> int:
            return 1
    "};
    assert_eq!(class_names(source), Vec::<String>::new());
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
fn entry_with_markers_makes_no_import_public() {
    let source = indoc! {"
        from ferropy import export
        from helpers import a
        @export
        def main() -> int:
            return a()
    "};
    assert_eq!(
        imported(source, &[("helpers.py", HELPERS)]),
        Vec::<String>::new()
    );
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
fn markers_take_precedence_over_dunder_all() {
    let source = indoc! {"
        from ferropy import export
        __all__ = ['listed']
        def listed() -> int:
            return 1
        @export
        def marked() -> int:
            return 2
    "};
    assert_eq!(names(source, &[]), ["marked"]);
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
