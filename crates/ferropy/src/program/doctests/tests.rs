use indoc::indoc;

use super::*;
use crate::testing;

fn names(code: &str) -> Vec<String> {
    names_on(code, PythonVersion::PY314)
}

fn names_on(code: &str, version: PythonVersion) -> Vec<String> {
    let found = testing::with_model(&[("input.py", code)], |model, body| {
        imports(body, &Dead::in_module(model, body), version)
    });
    found
        .into_iter()
        .map(|(stmt, _)| match stmt {
            Stmt::Import(import) => import.names[0].name.to_string(),
            Stmt::ImportFrom(import) => format!("from {}", import.module.unwrap()),
            _ => unreachable!(),
        })
        .collect()
}

#[test]
fn reads_examples_like_doctest() {
    let doc = "Text with >>> inside.\n\n    >>> import a\n    >>> if True:\n    ...     import b\n    \
               ...\n    output\n    >>> x = 1  # no import\n\t>>> import c\n>>>\n";
    assert_eq!(
        examples(doc),
        [
            "import a",
            "if True:\n    import b\n",
            "x = 1  # no import",
            "import c",
            "",
        ]
    );
}

#[test]
fn rejects_docstrings_doctest_rejects() {
    // doctest raises `ValueError` for the whole docstring, so none of its
    // examples run.
    for doc in [
        ">>> import a\n>>>import b\n",
        ">>> if True:\n  ...     import a\n",
        ">>> if True:\n    ...     import a\n",
        "  >>> import a\n output\n",
        ">>> import a  # doctest: SKIP\n",
        ">>> import a\n>>> # doctest: +ELLIPSIS\n",
    ] {
        assert!(examples(doc).is_empty(), "{doc:?}");
    }
}

#[test]
fn drops_examples_doctest_skips() {
    let doc = indoc! {r##"
        >>> import a  # doctest: +SKIP
        >>> import b  # doctest: +ELLIPSIS, +SKIP
        >>> import c  # doctest: +SKIP -SKIP
        >>> import d  # doctest:+NORMALIZE_WHITESPACE
        >>> if True:  # doctest: +SKIP
        ...     import e
        >>> import f  # "# doctest: +SKIP"
        >>> import g  #doctest: +SKIP"
        >>> import h  # not # doctest: +SKIP
        >>> import i  # doctest: +REGISTERED
    "##};
    assert_eq!(
        examples(doc),
        [
            "import c  # doctest: +SKIP -SKIP",
            "import d  # doctest:+NORMALIZE_WHITESPACE",
            "import f  # \"# doctest: +SKIP\"",
            "import g  #doctest: +SKIP\"",
            "import i  # doctest: +REGISTERED",
        ]
    );
}

#[test]
fn takes_output_lines_that_start_with_a_continuation_prompt_as_source() {
    assert_eq!(examples(">>> f()\n... \nmore"), ["f()\n"]);
}

#[test]
fn finds_imports_in_module_class_and_function_docstrings() {
    let code = indoc! {r#"
        """
        >>> import a
        """
        import ignored
        from typing import TYPE_CHECKING


        class C:
            """>>> from b import c"""

            def method(self):
                """
                >>> def f():
                ...     import d
                """


        if True:
            def g():
                "    >>> import e.f"
                ">>> import not_a_docstring"


        def h():
            x = 1
            """>>> import not_a_docstring_either"""


        def outer():
            def inner():
                """>>> import not_in_a_namespace"""


        if TYPE_CHECKING:
            def typed():
                """>>> import only_for_type_checkers"""
        else:
            def untyped():
                """>>> import g"""
    "#};
    assert_eq!(names(code), ["a", "from b", "d", "e.f", "g"]);
}

#[test]
fn cleans_docstrings_from_python_3_13() {
    // The output line lacks the prompt's indentation until the compiler
    // strips it from the first line.
    let code = "def f():\n    \"\"\"  >>> import a\n output\n    \"\"\"\n\n\
                __test__ = {\"b\": \"\"\"  >>> import b\n output\"\"\"}\n";
    assert_eq!(names_on(code, PythonVersion::PY312), Vec::<String>::new());
    assert_eq!(names_on(code, PythonVersion::PY313), ["a"]);
    assert_eq!(
        clean("  first\n\t  second\n            third\n    \n   "),
        "first\nsecond\n  third\n\n"
    );
}

#[test]
fn finds_imports_in_module_test_dictionaries() {
    let code = indoc! {r#"
        __test__ = {"a": ">>> import a"}
        if True:
            __test__: dict = {"b": ">>> import b", "c": f, "d": "text"}
        other = {"e": ">>> import e"}


        class C:
            __test__ = {"f": ">>> import f"}


        def g():
            __test__ = {"h": ">>> import h"}
    "#};
    assert_eq!(names(code), ["a", "b"]);
}

#[test]
fn finds_imports_of_doctest_that_run() {
    let runs = |code| {
        testing::with_model(&[("input.py", code)], |model, body| {
            runs(body, &Dead::in_module(model, body))
        })
    };
    assert!(runs("def main():\n    import doctest\n"));
    assert!(runs("from doctest import testmod\n"));
    assert!(runs("import os, doctest.x\n"));
    assert!(!runs("import doctests\n"));
    assert!(!runs("from .doctest import testmod\n"));
    assert!(!runs(indoc! {"
        from typing import TYPE_CHECKING
        if TYPE_CHECKING:
            import doctest
    "}));
}

#[test]
fn skips_examples_that_do_not_parse() {
    let code = indoc! {r#"
        def f():
            """
            >>> import (
            >>> import a
            """
    "#};
    assert_eq!(names(code), ["a"]);
}

#[test]
fn keeps_imports_that_an_example_guards() {
    // The module may rebind the name before the example runs.
    let code = indoc! {r#"
        """
        >>> if TYPE_CHECKING:
        ...     import a
        >>> if False:
        ...     import b
        """
    "#};
    assert_eq!(names(code), ["a"]);
}
