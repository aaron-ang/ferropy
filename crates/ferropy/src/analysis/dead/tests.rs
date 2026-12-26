use indoc::{formatdoc, indoc};

use super::*;
use crate::testing;

// The code of `source` that never runs, beside `files`.
fn dead_beside(source: &str, files: &[(&str, &str)]) -> Vec<String> {
    let modules = [&[("input.py", source)], files].concat();
    testing::with_model(&modules, |model, body| {
        Dead::in_module(model, body)
            .0
            .into_iter()
            .map(|range| source[range].to_owned())
            .collect()
    })
}

fn dead(source: &str) -> Vec<String> {
    dead_beside(source, &[])
}

#[test]
fn code_after_a_terminal_statement_never_runs() {
    assert_eq!(
        dead(indoc! {"
            def run(items):
                for item in items:
                    if item:
                        continue
                        a
                    break
                    b
                else:
                    raise ValueError
                    c
                match items:
                    case []:
                        return
                        d
                def inner():
                    return
                    e
                return
                f
                g
        "}),
        ["a", "b", "c", "d", "e", "f\n    g"]
    );
}

#[test]
fn branches_of_literal_tests_never_run() {
    assert_eq!(
        dead(indoc! {"
            if False:
                a
            elif 1:
                live
            elif unknown:
                b
            else:
                c
            if not None:
                live
            else:
                d
            while 0:
                e
            else:
                live
            while True:
                live
            else:
                f
        "}),
        ["a", "b", "c", "d", "e", "f"]
    );
}

// ty calls each of these unreachable whatever it infers, but an interrupt
// runs them.
#[test]
fn code_that_an_interrupt_reaches_may_run() {
    for source in [
        indoc! {"
            while True:
                try:
                    x = 1
                except KeyboardInterrupt:
                    break
            live
        "},
        indoc! {"
            try:
                while True:
                    pass
            finally:
                live
        "},
        indoc! {"
            from contextlib import suppress
            with suppress(KeyboardInterrupt):
                while True:
                    pass
            live
        "},
        indoc! {"
            def run():
                try:
                    return 1
                except KeyboardInterrupt:
                    pass
                live
        "},
    ] {
        assert!(dead(source).is_empty(), "{source}");
    }
}

#[test]
fn code_that_only_annotations_rule_out_may_run() {
    assert_eq!(
        dead(indoc! {"
            def run(value: int):
                if isinstance(value, str):
                    live
        "}),
        [""; 0]
    );
}

#[test]
fn checks_of_the_release_and_platform_are_constant() {
    assert_eq!(
        dead(indoc! {"
            import sys
            from sys import platform, version_info as version
            if sys.version_info < (3, 12):
                a
            if version >= (3, 12) and platform != 'none':
                live
            else:
                b
            if sys.platform.startswith('none'):
                c
            if sys.flags.optimize:
                live
        "}),
        ["a", "b", "c"]
    );
    let shadowed = indoc! {"
        import sys
        sys = object()
        if sys.version_info < (3, 12):
            live
    "};
    assert_eq!(dead(shadowed), [""; 0]);
}

#[test]
fn checks_of_what_the_module_changes_may_be_true() {
    for write in [
        "sys.platform = 'none'",
        "system.platform = 'none'",
        "alias = sys\nalias.platform = 'none'",
        "def patch():\n    sys.platform = 'none'",
        "setattr(sys, 'platform', 'none')",
        "setattr(sys, name(), 'none')",
        // ty takes this branch as unreachable.
        "if not TYPE_CHECKING:\n    system.platform = 'none'",
    ] {
        let source = formatdoc! {"
            import sys
            import sys as system
            from sys import platform
            from typing import TYPE_CHECKING
            {write}
            if sys.platform == 'none':
                live
            if platform == 'none':
                live
        "};
        assert_eq!(dead(&source), [""; 0], "{source}");
    }
}

#[test]
fn changes_of_other_attributes_keep_checks_constant() {
    let source = indoc! {"
        import sys
        class Build:
            def __init__(self):
                self.version_info = (0,)
                setattr(self, 'version_info', (0,))
        sys.platform = 'none'
        if sys.version_info < (3, 12):
            a
    "};
    assert_eq!(dead(source), ["a"]);
}

#[test]
fn typing_constant_is_false() {
    for (import, test) in [
        ("from typing import TYPE_CHECKING", "TYPE_CHECKING"),
        (
            "from typing_extensions import TYPE_CHECKING",
            "TYPE_CHECKING",
        ),
        ("import typing", "typing.TYPE_CHECKING"),
        ("import typing as t", "t.TYPE_CHECKING"),
        ("import typing_extensions as t", "t.TYPE_CHECKING"),
        ("TYPE_CHECKING = False", "TYPE_CHECKING"),
        ("TYPE_CHECKING: bool = False", "TYPE_CHECKING"),
    ] {
        let source = formatdoc! {"
            {import}
            if {test}:
                a
            else:
                live
            if not {test}:
                live
            else:
                b
            def run():
                if {test}:
                    c
        "};
        assert_eq!(dead(&source), ["a", "b", "c"], "{source}");
    }
}

#[test]
fn a_fallback_definition_keeps_the_constant_false() {
    let source = indoc! {"
        try:
            from typing import TYPE_CHECKING
        except ImportError:
            TYPE_CHECKING = False
        if TYPE_CHECKING:
            a
    "};
    assert_eq!(dead(source), ["a"]);
}

#[test]
fn another_type_checking_may_be_true() {
    for (setup, test) in [
        (
            "from typing import TYPE_CHECKING\nTYPE_CHECKING = True",
            "TYPE_CHECKING",
        ),
        ("from other import TYPE_CHECKING", "TYPE_CHECKING"),
        ("from .typing import TYPE_CHECKING", "TYPE_CHECKING"),
        (
            "from typing import TYPE_CHECKING\nfrom missing import *",
            "TYPE_CHECKING",
        ),
        (
            "from typing import TYPE_CHECKING\ndef set():\n    global TYPE_CHECKING\n    TYPE_CHECKING = True",
            "TYPE_CHECKING",
        ),
        // ty takes this branch as unreachable.
        (
            "from typing import TYPE_CHECKING\nif not TYPE_CHECKING:\n    TYPE_CHECKING = True",
            "TYPE_CHECKING",
        ),
        (
            "class Flags:\n    TYPE_CHECKING = True",
            "Flags.TYPE_CHECKING",
        ),
        ("import typing\ntyping = object()", "typing.TYPE_CHECKING"),
        ("import other as typing", "typing.TYPE_CHECKING"),
        ("", "TYPE_CHECKING"),
        (
            "TYPE_CHECKING = []\nTYPE_CHECKING.append(1)",
            "TYPE_CHECKING",
        ),
    ] {
        let source = format!("{setup}\nif {test}:\n    live\n");
        assert!(dead(&source).is_empty(), "{source}");
    }
    let parameter = indoc! {"
        from typing import TYPE_CHECKING
        def run(TYPE_CHECKING):
            if TYPE_CHECKING:
                live
    "};
    assert_eq!(dead(parameter), [""; 0]);
}

#[test]
fn a_local_typing_module_may_define_the_constant_as_true() {
    for module in ["typing", "typing_extensions"] {
        for (import, test) in [
            (
                format!("from {module} import TYPE_CHECKING"),
                "TYPE_CHECKING",
            ),
            (format!("import {module} as t"), "t.TYPE_CHECKING"),
        ] {
            let source = format!("{import}\nif {test}:\n    live\n");
            let local = (&*format!("{module}.py"), "TYPE_CHECKING = True\n");
            assert!(dead_beside(&source, &[local]).is_empty(), "{source}");
        }
    }
}
