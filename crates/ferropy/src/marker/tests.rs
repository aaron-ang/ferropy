use indoc::{formatdoc, indoc};
use ruff_db::system::SystemPath;
use ruff_python_ast::Stmt;

use crate::analysis::{self, Purpose};
use crate::codegen::{self, Compiles, Crate, Request};
use crate::diagnostics::OutputFormat;
use crate::marker;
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

// The top-level functions of the entry module that the marker marks.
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
                marker::marked(program, 0, def).then(|| def.name.to_string())
            })
            .collect()
    })
}

// The line and construct of each misplaced marker in the entry module.
fn misplaced_lines(source: &str) -> Vec<(usize, &'static str)> {
    with_program(source, &[], |program| {
        marker::misplaced(program)
            .into_iter()
            .map(|(_, range, construct)| {
                let line = source[..range.start().to_usize()].matches('\n').count() + 1;
                (line, construct)
            })
            .collect()
    })
}

#[test]
fn aliases_mark_functions() {
    for (import, decorator) in [
        ("import ferropy", "ferropy.native"),
        ("import ferropy as f", "f.native"),
        ("from ferropy import native", "native"),
        ("from ferropy import native as n", "n"),
    ] {
        let source = formatdoc! {"
            {import}
            def helper() -> int:
                return 1
            @{decorator}
            def chosen() -> int:
                return helper()
        "};
        assert_eq!(names(&source, &[]), ["chosen"]);
    }
}

#[test]
fn type_only_imports_do_not_supply_markers() {
    for (import, decorator) in [
        ("from ferropy import native", "native"),
        ("from ferropy import native as mark", "mark"),
        ("import ferropy as compiler", "compiler.native"),
        ("from helper import mark", "mark"),
        ("import helper", "helper.mark"),
    ] {
        let source = formatdoc! {"
            from typing import TYPE_CHECKING
            if TYPE_CHECKING:
                {import}
            @{decorator}
            def chosen() -> int:
                return 1
        "};
        assert_eq!(
            names(
                &source,
                &[("helper.py", "from ferropy import native as mark\n")]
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
        ("from helper import compiler", "compiler.native"),
    ] {
        let source = formatdoc! {"
            {import}
            @{decorator}
            def chosen() -> int:
                return 1
        "};
        let helper = indoc! {"
            from typing import TYPE_CHECKING
            if TYPE_CHECKING:
                from ferropy import native as mark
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
    for decorator in ["(native,)[0]", "native if True else native", "alias"] {
        let source = formatdoc! {"
            from typing import TYPE_CHECKING
            if TYPE_CHECKING:
                from ferropy import native
            alias = (native,)[0]
            @{decorator}
            def chosen() -> int:
                return 1
        "};
        assert_eq!(names(&source, &[]), Vec::<String>::new());
    }
}

#[test]
fn a_local_function_named_native_is_not_the_marker() {
    let source = indoc! {"
        def native(x):
            return x
        @native
        def chosen() -> int:
            return 1
    "};
    assert_eq!(names(source, &[]), Vec::<String>::new());
}

#[test]
fn local_package_does_not_impersonate_the_marker() {
    let source = indoc! {"
        import ferropy
        @ferropy.native
        def chosen() -> int:
            return 1
    "};
    let package = indoc! {"
        def native(x):
            return x
    "};
    assert_eq!(
        names(source, &[("ferropy.py", package)]),
        Vec::<String>::new()
    );
}

#[test]
fn reexports_resolve_to_the_original_marker() {
    let source = indoc! {"
        from markers import api, mark
        @mark
        def chosen() -> int:
            return 1
        @api.native
        def aliased() -> int:
            return 2
        def unmarked() -> int:
            return 3
    "};
    let markers = "import ferropy as api\nfrom ferropy import native as mark\n";
    assert_eq!(
        names(source, &[("markers.py", markers)]),
        ["chosen", "aliased"]
    );
}

#[test]
fn local_package_and_reexports_do_not_impersonate_the_marker() {
    let source = indoc! {"
        from markers import mark
        @mark
        def chosen() -> int:
            return 1
    "};
    let package = indoc! {"
        def native(x):
            return x
    "};
    assert_eq!(
        names(
            source,
            &[
                ("markers.py", "from ferropy import native as mark\n"),
                ("ferropy/__init__.py", package),
            ],
        ),
        Vec::<String>::new()
    );
}

#[test]
fn reassigned_import_alias_does_not_mark() {
    let source = indoc! {"
        from ferropy import native as mark
        def identity(function):
            return function
        mark = identity
        @mark
        def chosen() -> int:
            return 1
    "};
    assert_eq!(names(source, &[]), Vec::<String>::new());
}

#[test]
fn decorator_preserves_the_annotated_signature() {
    with_program(
        indoc! {"
            from typing import assert_type
            from ferropy import native

            @native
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

#[test]
fn functions_and_methods_of_top_level_classes_take_the_marker() {
    let source = indoc! {"
        from ferropy import native
        @native
        def area() -> int:
            return 1
        class Shape:
            @native
            def area(self) -> int:
                return 1
    "};
    assert_eq!(misplaced_lines(source), Vec::new());
}

#[test]
fn other_places_reject_the_marker() {
    let source = indoc! {"
        from functools import cache
        from ferropy import native
        @native
        class Shape:
            class Inner:
                @native
                def area(self) -> int:
                    return 1
        def outer() -> int:
            @native
            def inner() -> int:
                return 1
            return inner()
        if True:
            @native
            def block() -> int:
                return 1
        @native
        @cache
        def stacked() -> int:
            return 1
    "};
    let elsewhere = "native marker on a function other than a top-level function or a method \
                     of a top-level class";
    assert_eq!(
        misplaced_lines(source),
        [
            (3, "native marker on a class"),
            (6, elsewhere),
            (10, elsewhere),
            (15, elsewhere),
            (18, "native marker with another decorator"),
        ]
    );
}

#[test]
fn computed_markers_are_rejected() {
    let source = indoc! {"
        from typing import TYPE_CHECKING
        from ferropy import native
        if TYPE_CHECKING:
            from ferropy import native as checked
        mark = native if True else native
        @mark
        def aliased(value):
            return value
        @(native,)[0]
        def direct(value):
            return value
        @(checked,)[0]
        def type_only(value):
            return value
        @checked
        def named(value):
            return value
    "};
    let computed = "native marker that an expression other than a name or an attribute computes";
    assert_eq!(
        misplaced_lines(source),
        [(6, computed), (9, computed), (12, computed)]
    );
    assert_eq!(names(source, &[]), Vec::<String>::new());
}

// No code can read the types of this program, so all of it runs from source.
#[test]
fn programs_without_native_code_fail_marked_functions() {
    let source = indoc! {"
        from ferropy import native

        type N[T] = int | list[N[list[T]]]


        class Box:
            @native
            def show(self) -> None:
                print(1)


        @native
        def show(x: int) -> None:
            print(x)


        def plain(x: N[int]) -> None:
            print(x)
    "};
    let unmarked = source
        .replace("@native", "")
        .replace("from ferropy import native", "");
    let report = |source: &str, version: &str| {
        let dir = tempfile::tempdir().unwrap();
        testing::write(dir.path(), &[("input.py", source)]);
        let path = dir.path().join("input.py");
        let request = Request {
            path: SystemPath::from_std_path(&path).unwrap(),
            python: Some(version.parse().unwrap()),
            format: OutputFormat::Concise,
            missing: &[],
            include: &[],
            target: &|_| panic!("the program has no extension modules"),
            stdlib: &|_| panic!("the program has no includes"),
            decode: &|_, _| Ok(None),
        };
        let compiles: &Compiles = &|_, modules| Ok(vec![true; modules.len()]);
        let build = codegen::sources(&request, Some(compiles));
        let build = build.map_or_else(|error| error.to_string(), |_| String::new());
        // `check` reports the same functions, with or without includes.
        let explained = codegen::explain(&request, compiles).unwrap().to_string();
        let check = codegen::emit_rust(request.path, request.python, request.format, Crate::Binary);
        let check = check.unwrap_err().to_string();
        assert_eq!(explained, check);
        [build, check].map(|errors| {
            let lines = errors
                .lines()
                .map(|line| line.split_once("input.py").unwrap().1);
            lines.collect::<Vec<_>>().join("\n")
        })
    };
    let [built, checked] = report(source, "3.12");
    insta::assert_snapshot!(built, @"
    :8:9: error[native-marker] `Box.show` is marked native but needs the interpreter: a recursive type alias whose type arguments grow
    :13:5: error[native-marker] `show` is marked native but needs the interpreter: a recursive type alias whose type arguments grow
    ");
    insta::assert_snapshot!(checked, @"
    :3:24: error[unsupported-type] recursive type alias `N` whose type arguments grow is not supported
    :8:9: error[native-marker] `Box.show` is marked native but needs the interpreter: a recursive type alias whose type arguments grow
    :13:5: error[native-marker] `show` is marked native but needs the interpreter: a recursive type alias whose type arguments grow
    ");
    let misplaced = format!("{unmarked}\n\n@native\nclass Marked:\n    pass\n");
    let misplaced = misplaced.replace("\ntype", "from ferropy import native\ntype");
    let [built, checked] = report(&misplaced, "3.12");
    insta::assert_snapshot!(built, @":21:1: error[native-marker] native marker on a class is not supported");
    insta::assert_snapshot!(checked, @"
    :3:24: error[unsupported-type] recursive type alias `N` whose type arguments grow is not supported
    :21:1: error[native-marker] native marker on a class is not supported
    ");
    // Every function runs from source on a free-threaded build.
    for (source, version) in [(source, "3.14t"), (&unmarked, "3.12")] {
        let [built, checked] = report(source, version);
        assert_eq!(built, "");
        assert!(!checked.contains("native-marker"), "{checked}");
    }
}
