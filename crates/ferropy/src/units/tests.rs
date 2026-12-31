//! Feed emitter failures to `report` directly. No known program makes the
//! emitter fail without an error, and the gate rejects the scopes and
//! statements many cases need, so these tests isolate each rule from the
//! gate's errors.

use indoc::{formatdoc, indoc};
use ruff_db::system::SystemPath;
use ruff_python_ast::PythonVersion;
use ruff_text_size::{TextRange, TextSize};

use super::Mode;
use crate::analysis::{self, Purpose, classes::Classes};
use crate::codegen::{self, Crate};
use crate::diagnostics::{OutputFormat, Report};
use crate::program::Program;
use crate::{testing, validation};

fn notes(files: &[(&str, &str)], failures: &[(&str, &str, usize)]) -> Vec<String> {
    let directory = tempfile::tempdir().unwrap();
    // The renderer prints the entry by the given path and other modules by
    // their canonical paths, which differ under a temporary directory's
    // short name on Windows.
    let root = dunce::canonicalize(directory.path()).unwrap();
    testing::write(&root, files);
    let path = root.join(files[0].0);
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, Some(PythonVersion::PY312), Purpose::Inspect).unwrap();
    let program = Program::load(&db, file, path, "__main__", None);
    let silenced: Vec<_> = failures
        .iter()
        .map(|&(name, text, len)| {
            let module = program
                .modules
                .iter()
                .position(|module| {
                    let path = module.model.file().path(&db);
                    path.as_system_path()
                        .and_then(SystemPath::file_name)
                        .is_some_and(|file_name| file_name == name)
                })
                .unwrap();
            let source = files.iter().find(|(file, _)| *file == name).unwrap().1;
            let start = TextSize::try_from(source.find(text).unwrap()).unwrap();
            (
                module,
                TextRange::at(start, TextSize::try_from(len).unwrap()),
            )
        })
        .collect();
    let mut report = Report::default();
    super::report_strict(&program, &mut report, &silenced);
    let rendered = report
        .render(&db, file, path, OutputFormat::Concise)
        .to_string();
    rendered
        .lines()
        .filter_map(|line| line.split_once(" info[fallback] "))
        .map(|(position, note)| {
            let position = position.rsplit(['/', '\\']).next().unwrap();
            format!("{position} {note}")
        })
        .collect()
}

fn single(source: &str, failures: &[(&str, usize)]) -> Vec<String> {
    let failures: Vec<_> = failures
        .iter()
        .map(|&(text, len)| ("input.py", text, len))
        .collect();
    notes(&[("input.py", source)], &failures)
}

#[test]
fn emitter_failures_fall_back() {
    let source = indoc! {"
        def f(n: int) -> int:
            return n


        def g() -> None:
            print(1)
    "};
    assert_eq!(
        single(source, &[("f(n", 1), ("print(1)", 8)]),
        [
            "input.py:1:5: `f` needs the interpreter: the emitter failed on its signature",
            "input.py:5:5: `g` needs the interpreter: the emitter failed on a statement in it",
        ]
    );
}

#[test]
fn local_scopes_bind_no_globals() {
    let source = indoc! {"
        def reset() -> None:
            global total
            total = 1


        class Counter:
            total = 2

            def count(self) -> int:
                total = 3
                return total


        print([total for total in range(3)])
    "};
    assert_eq!(
        single(source, &[("total = 1", 9)]),
        ["input.py:1:5: `reset` needs the interpreter: the emitter failed on a statement in it"]
    );
}

#[test]
fn global_declarations_without_stores_bind_nothing() {
    let source = indoc! {"
        total = 1


        def declare() -> None:
            global total
            print(1)


        def reader() -> int:
            return total
    "};
    assert_eq!(
        single(source, &[("print(1)", 8)]),
        ["input.py:4:5: `declare` needs the interpreter: the emitter failed on a statement in it"]
    );
}

#[test]
fn unreachable_global_bindings_bind_nothing() {
    for binding in [
        "total = 2",
        "total += 1",
        "del total",
        "from math import pi as total",
    ] {
        let source = formatdoc! {"
            total = 1


            def writer() -> None:
                global total
                print(1)
                return
                {binding}


            def reader() -> int:
                return total
        "};
        assert_eq!(
            single(&source, &[("print(1)", 8)]),
            [
                "input.py:4:5: `writer` needs the interpreter: the emitter failed on a statement in it"
            ],
            "{binding}"
        );
    }
}

#[test]
fn unreachable_nested_global_bindings_bind_nothing() {
    let source = indoc! {"
        total = 1


        def writer() -> None:
            print(1)
            return

            def inner() -> None:
                global total
                total = 2
                del total


        def reader() -> int:
            return total
    "};
    assert_eq!(
        single(source, &[("print(1)", 8)]),
        ["input.py:4:5: `writer` needs the interpreter: the emitter failed on a statement in it"]
    );
}

#[test]
fn loop_control_tails_bind_nothing() {
    for terminal in ["break", "continue"] {
        let source = formatdoc! {"
            total = 1


            def writer() -> None:
                global total
                print(1)
                for item in (1, 2):
                    {terminal}
                    total = 2


            def reader() -> int:
                return total
        "};
        assert_eq!(
            single(&source, &[("print(1)", 8)]),
            [
                "input.py:4:5: `writer` needs the interpreter: the emitter failed on a statement in it"
            ],
            "{terminal}"
        );
    }
}

#[test]
fn finally_override_does_not_prune_later_global_writes() {
    let source = indoc! {"
        total = 1


        def writer() -> None:
            global total
            print(1)
            for item in (1, 2):
                try:
                    return
                finally:
                    break
            total = 2


        def reader() -> int:
            return total
    "};
    assert_eq!(
        single(source, &[("print(1)", 8)]),
        [
            "input.py:1:1: the top level of `__main__` needs the interpreter: it binds `total`, which code in the interpreter also binds",
            "input.py:4:5: `writer` needs the interpreter: the emitter failed on a statement in it",
            "input.py:15:5: `reader` needs the interpreter: it reads `total`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn global_bindings_in_dead_branches_bind_nothing() {
    for condition in ["False", "TYPE_CHECKING"] {
        let source = formatdoc! {"
            from typing import TYPE_CHECKING
            total = 1


            def writer() -> None:
                global total
                print(1)
                if {condition}:
                    total = 2
                    del total


            def reader() -> int:
                return total
        "};
        assert_eq!(
            single(&source, &[("print(1)", 8)]),
            [
                "input.py:5:5: `writer` needs the interpreter: the emitter failed on a statement in it"
            ],
            "{condition}"
        );
    }
}

#[test]
fn reachable_conditional_global_bindings_still_bind() {
    let source = indoc! {"
        total = 1


        def writer(change: bool) -> None:
            global total
            print(1)
            if change:
                total = 2


        def reader() -> int:
            return total
    "};
    assert_eq!(
        single(source, &[("print(1)", 8)]),
        [
            "input.py:1:1: the top level of `__main__` needs the interpreter: it binds `total`, which code in the interpreter also binds",
            "input.py:4:5: `writer` needs the interpreter: the emitter failed on a statement in it",
            "input.py:11:5: `reader` needs the interpreter: it reads `total`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn type_checking_conditional_global_bindings_still_bind() {
    for (condition, when_true, when_false) in [
        ("not TYPE_CHECKING", "total = 2", "pass"),
        ("TYPE_CHECKING", "pass", "total = 2"),
    ] {
        let source = formatdoc! {"
            from typing import TYPE_CHECKING
            total = 1


            def writer() -> None:
                global total
                print(1)
                if {condition}:
                    {when_true}
                else:
                    {when_false}


            def reader() -> int:
                return total
        "};
        assert_eq!(
            single(&source, &[("print(1)", 8)]),
            [
                "input.py:2:1: the top level of `__main__` needs the interpreter: it binds `total`, which code in the interpreter also binds",
                "input.py:5:5: `writer` needs the interpreter: the emitter failed on a statement in it",
                "input.py:14:5: `reader` needs the interpreter: it reads `total`, which code in the interpreter binds",
            ],
            "{condition}"
        );
    }
}

#[test]
fn opaque_type_checking_alias_does_not_prune_global_writes() {
    let source = indoc! {"
        from flags import FLAG
        total = 1


        def writer() -> None:
            global total
            print(1)
            if not FLAG:
                total = 2


        def reader() -> int:
            return total
    "};
    // The stub hides the runtime module's TYPE_CHECKING read from Program.modules.
    let files = [
        ("input.py", source),
        (
            "flags.pyi",
            "from typing import Literal\nFLAG: Literal[True]\n",
        ),
        (
            "flags.py",
            "from typing import TYPE_CHECKING\nFLAG = TYPE_CHECKING\n",
        ),
    ];
    assert_eq!(
        notes(&files, &[("input.py", "print(1)", 8)]),
        [
            "input.py:2:1: the top level of `__main__` needs the interpreter: it binds `total`, which code in the interpreter also binds",
            "input.py:5:5: `writer` needs the interpreter: the emitter failed on a statement in it",
            "input.py:12:5: `reader` needs the interpreter: it reads `total`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn unreachable_star_imports_bind_nothing() {
    let source = indoc! {"
        def show() -> None:
            print(1)


        print(0)
        raise RuntimeError()
        from math import *
    "};
    assert_eq!(
        single(source, &[("print(0)", 8)]),
        [
            "input.py:5:1: the top level of `__main__` needs the interpreter: the emitter failed on a statement in it"
        ]
    );
}

#[test]
fn nested_scopes_bind_the_globals_they_declare() {
    let source = indoc! {"
        n = 0


        def outer() -> None:
            def inner() -> None:
                global n
                n = 1

            print(1)


        def reader() -> int:
            return n
    "};
    assert_eq!(
        single(source, &[("print(1)", 8)]),
        [
            "input.py:1:1: the top level of `__main__` needs the interpreter: it binds `n`, which code in the interpreter also binds",
            "input.py:4:5: `outer` needs the interpreter: the emitter failed on a statement in it",
            "input.py:12:5: `reader` needs the interpreter: it reads `n`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn nested_scopes_use_their_own_declarations() {
    let source = indoc! {"
        m = 0
        x = 0


        def declares() -> None:
            global m

            def inner() -> None:
                m = 1

            print(2)


        def encloses() -> None:
            x = 1

            def inner() -> None:
                nonlocal x
                x = 2

            print(3)


        def reader() -> int:
            return m + x
    "};
    assert_eq!(
        single(source, &[("print(2)", 8), ("print(3)", 8)]),
        [
            "input.py:5:5: `declares` needs the interpreter: the emitter failed on a statement in it",
            "input.py:14:5: `encloses` needs the interpreter: the emitter failed on a statement in it",
        ]
    );
}

#[test]
fn deletions_bind() {
    let files = [
        (
            "input.py",
            indoc! {"
                import util

                x = 0


                def forget() -> None:
                    global x
                    del (x,)
                    print(1)


                def drop() -> None:
                    del util.X
                    print(2)


                def read_x() -> int:
                    return x


                def read_util() -> int:
                    return util.X
            "},
        ),
        ("util.py", "X = 1\n"),
    ];
    let failures = [("input.py", "print(1)", 8), ("input.py", "print(2)", 8)];
    assert_eq!(
        notes(&files, &failures),
        [
            "input.py:3:1: the top level of `__main__` needs the interpreter: it binds `x`, which code in the interpreter also binds",
            "input.py:6:5: `forget` needs the interpreter: the emitter failed on a statement in it",
            "input.py:12:5: `drop` needs the interpreter: the emitter failed on a statement in it",
            "input.py:17:5: `read_x` needs the interpreter: it reads `x`, which code in the interpreter binds",
            "input.py:21:5: `read_util` needs the interpreter: it reads `util.X`, which code in the interpreter binds",
            "util.py:1:1: the top level of `util` needs the interpreter: it binds `X`, which code in the interpreter also binds",
        ]
    );
}

#[test]
fn module_attribute_stores_bind() {
    let files = [
        (
            "input.py",
            indoc! {"
                import util as u


                def assign() -> None:
                    u.X = 2
                    print(1)


                def increment() -> None:
                    u.Y += 1
                    print(2)


                def fill() -> None:
                    print([0 for u.Z in range(2)])
                    print(3)


                def read_x() -> int:
                    return u.X


                def read_y() -> int:
                    return u.Y


                def read_z() -> int:
                    return u.Z
            "},
        ),
        ("util.py", ""),
    ];
    let failures = [
        ("input.py", "print(1)", 8),
        ("input.py", "print(2)", 8),
        ("input.py", "print(3)", 8),
    ];
    assert_eq!(
        notes(&files, &failures),
        [
            "input.py:4:5: `assign` needs the interpreter: the emitter failed on a statement in it",
            "input.py:9:5: `increment` needs the interpreter: the emitter failed on a statement in it",
            "input.py:14:5: `fill` needs the interpreter: the emitter failed on a statement in it",
            "input.py:19:5: `read_x` needs the interpreter: it reads `u.X`, which code in the interpreter binds",
            "input.py:23:5: `read_y` needs the interpreter: it reads `u.Y`, which code in the interpreter binds",
            "input.py:27:5: `read_z` needs the interpreter: it reads `u.Z`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn comprehension_subscript_targets_read() {
    let files = [
        (
            "input.py",
            indoc! {"
                import util


                def index() -> None:
                    a = [0]
                    print([0 for a[util.X] in range(1)])
            "},
        ),
        ("util.py", "X = 0\nprint(1)\n"),
    ];
    assert_eq!(
        notes(&files, &[("util.py", "print(1)", 8)]),
        [
            "input.py:4:5: `index` needs the interpreter: it reads `util.X`, which code in the interpreter binds",
            "util.py:2:1: the top level of `util` needs the interpreter: the emitter failed on a statement in it",
        ]
    );
}

#[test]
fn walrus_in_comprehensions_binds_the_enclosing_scope() {
    let source = indoc! {"
        y = 0


        def fill() -> None:
            global y
            print([(y := i) for i in range(2)])
            print(1)


        def reader() -> int:
            return y
    "};
    assert_eq!(
        single(source, &[("print(1)", 8)]),
        [
            "input.py:1:1: the top level of `__main__` needs the interpreter: it binds `y`, which code in the interpreter also binds",
            "input.py:4:5: `fill` needs the interpreter: the emitter failed on a statement in it",
            "input.py:10:5: `reader` needs the interpreter: it reads `y`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn setattr_and_delattr_bind() {
    let files = [
        (
            "input.py",
            indoc! {"
                import util


                def named() -> None:
                    setattr(util, 'X', 2)
                    print(1)


                def removed() -> None:
                    delattr(util, 'Y')
                    print(2)


                def computed(key: str) -> None:
                    setattr(util, key, 2)
                    print(3)


                def read_x() -> int:
                    return util.X


                def read_y() -> int:
                    return util.Y


                def read_z() -> int:
                    return util.Z
            "},
        ),
        ("util.py", "X = 1\nY = 1\nZ = 1\n"),
    ];
    let failures = [
        ("input.py", "print(1)", 8),
        ("input.py", "print(2)", 8),
        ("input.py", "print(3)", 8),
    ];
    assert_eq!(
        notes(&files, &failures),
        [
            "input.py:4:5: `named` needs the interpreter: the emitter failed on a statement in it",
            "input.py:9:5: `removed` needs the interpreter: the emitter failed on a statement in it",
            "input.py:14:5: `computed` needs the interpreter: the emitter failed on a statement in it",
            "input.py:19:5: `read_x` needs the interpreter: it reads `util.X`, which code in the interpreter binds",
            "input.py:23:5: `read_y` needs the interpreter: it reads `util.Y`, which code in the interpreter binds",
            "input.py:27:5: `read_z` needs the interpreter: it reads `util.Z`, which `setattr(util, key, 2)` may bind",
            "util.py:1:1: the top level of `util` needs the interpreter: it binds `X`, which code in the interpreter also binds",
        ]
    );
}

#[test]
fn setattr_writes_reference_owners() {
    let files = [
        (
            "input.py",
            indoc! {"
                import util


                def named() -> None:
                    setattr(util, 'X', 2)


                def computed(key: str) -> None:
                    setattr(util, key, 2)
            "},
        ),
        ("util.py", "X = 1\nprint(1)\n"),
    ];
    assert_eq!(
        notes(&files, &[("util.py", "print(1)", 8)]),
        [
            "input.py:4:5: `named` needs the interpreter: it binds `util.X`, which code in the interpreter also binds",
            "input.py:8:5: `computed` needs the interpreter: it binds `util.X`, which code in the interpreter also binds",
            "util.py:2:1: the top level of `util` needs the interpreter: the emitter failed on a statement in it",
        ]
    );
}

#[test]
fn imports_in_functions_bind_declared_globals() {
    let files = [
        (
            "input.py",
            indoc! {"
                def reader() -> float:
                    return pi


                def load() -> None:
                    global pi
                    from util import pi
            "},
        ),
        ("util.py", "from math import *\n"),
    ];
    assert_eq!(
        notes(&files, &[("util.py", "from math import *", 18)]),
        [
            "input.py:1:5: `reader` needs the interpreter: it reads `pi`, which `from math import *` may bind",
            "input.py:5:5: `load` needs the interpreter: it reads `pi`, which `from math import *` may bind",
            "util.py:1:1: the top level of `util` needs the interpreter: the emitter failed on a statement in it",
        ]
    );
}

#[test]
fn star_imports_follow_exports() {
    let setter = |name: &str| {
        format!(
            "def set_{name}() -> None:\n    global {name}\n    {name} = 5\n    print('{name}')\n\n\n"
        )
    };
    let listed = format!(
        "__all__ = ['x', 'y', '_p']\nx = 1\ny = 2\nz = 3\n_p = 4\n\n\n{}{}{}",
        setter("y"),
        setter("z"),
        setter("_p"),
    );
    let changed = format!(
        "__all__ = ['x']\n__all__.append('w')\nx = 1\nw = 2\n\n\n{}",
        setter("w"),
    );
    let reexported = format!("v = 1\n_q = 2\n\n\n{}{}", setter("v"), setter("_q"));
    let files = [
        (
            "input.py",
            indoc! {"
                from listed import *
                from changed import *
                from middle import *


                def read_y() -> int:
                    return y


                def read_z() -> int:
                    return z


                def read_p() -> int:
                    return _p


                def read_w() -> int:
                    return w


                def read_v() -> int:
                    return v


                def read_q() -> int:
                    return _q
            "},
        ),
        ("listed.py", listed.as_str()),
        ("changed.py", changed.as_str()),
        ("middle.py", "from deep import *\n"),
        ("deep.py", reexported.as_str()),
    ];
    let failures = [
        ("listed.py", "print('y')", 10),
        ("listed.py", "print('z')", 10),
        ("listed.py", "print('_p')", 11),
        ("changed.py", "print('w')", 10),
        ("deep.py", "print('v')", 10),
        ("deep.py", "print('_q')", 11),
    ];
    assert_eq!(
        notes(&files, &failures),
        [
            "changed.py:4:1: the top level of `changed` needs the interpreter: it binds `w`, which code in the interpreter also binds",
            "changed.py:7:5: `set_w` needs the interpreter: the emitter failed on a statement in it",
            "deep.py:1:1: the top level of `deep` needs the interpreter: it binds `v`, which code in the interpreter also binds",
            "deep.py:5:5: `set_v` needs the interpreter: the emitter failed on a statement in it",
            "deep.py:11:5: `set__q` needs the interpreter: the emitter failed on a statement in it",
            "input.py:6:5: `read_y` needs the interpreter: it reads `y`, which code in the interpreter binds",
            "input.py:14:5: `read_p` needs the interpreter: it reads `_p`, which code in the interpreter binds",
            "input.py:18:5: `read_w` needs the interpreter: it reads `w`, which code in the interpreter binds",
            "input.py:22:5: `read_v` needs the interpreter: it reads `v`, which code in the interpreter binds",
            "listed.py:3:1: the top level of `listed` needs the interpreter: it binds `y`, which code in the interpreter also binds",
            "listed.py:8:5: `set_y` needs the interpreter: the emitter failed on a statement in it",
            "listed.py:14:5: `set_z` needs the interpreter: the emitter failed on a statement in it",
            "listed.py:20:5: `set__p` needs the interpreter: the emitter failed on a statement in it",
        ]
    );
}

#[test]
fn setattr_is_the_builtin_ty_resolves() {
    let files = [
        (
            "input.py",
            indoc! {"
                import builtins

                import helpers
                import util
                import util as u


                def aliased() -> None:
                    sa = setattr
                    sa(util, 'A', 2)
                    print(1)


                def qualified() -> None:
                    builtins.setattr(util, 'B', 2)
                    print(2)


                def renamed() -> None:
                    setattr(u, 'C', 2)
                    print(3)


                def custom() -> None:
                    helpers.setattr(util, 'D', 2)
                    print(4)


                def boxed(util: object) -> None:
                    setattr(util, 'E', 2)
                    print(5)


                def read_a() -> int:
                    return util.A


                def read_b() -> int:
                    return util.B


                def read_c() -> int:
                    return util.C


                def read_d() -> int:
                    return util.D


                def read_e() -> int:
                    return util.E
            "},
        ),
        ("util.py", ""),
        (
            "helpers.py",
            "def setattr(obj: object, name: str, value: int) -> None:\n    pass\n",
        ),
    ];
    let failures = [
        ("input.py", "print(1)", 8),
        ("input.py", "print(2)", 8),
        ("input.py", "print(3)", 8),
        ("input.py", "print(4)", 8),
        ("input.py", "print(5)", 8),
    ];
    assert_eq!(
        notes(&files, &failures),
        [
            "input.py:8:5: `aliased` needs the interpreter: the emitter failed on a statement in it",
            "input.py:14:5: `qualified` needs the interpreter: the emitter failed on a statement in it",
            "input.py:19:5: `renamed` needs the interpreter: the emitter failed on a statement in it",
            "input.py:24:5: `custom` needs the interpreter: the emitter failed on a statement in it",
            "input.py:29:5: `boxed` needs the interpreter: the emitter failed on a statement in it",
            "input.py:34:5: `read_a` needs the interpreter: it reads `util.A`, which code in the interpreter binds",
            "input.py:38:5: `read_b` needs the interpreter: it reads `util.B`, which code in the interpreter binds",
            "input.py:42:5: `read_c` needs the interpreter: it reads `util.C`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn nested_star_imports_may_bind_any_name() {
    let source = indoc! {"
        if True:
            from math import *
        print(0)


        def show() -> None:
            print(1)
    "};
    assert_eq!(
        single(source, &[("print(0)", 8)]),
        [
            "input.py:3:1: the top level of `__main__` needs the interpreter: the emitter failed on a statement in it",
            "input.py:6:5: `show` needs the interpreter: it calls `print`, which `from math import *` may bind",
        ]
    );
}

#[test]
fn star_imports_take_only_listed_names_from_external_stars() {
    let files = [
        (
            "input.py",
            indoc! {"
                from middle import *


                def area() -> float:
                    return pi


                def show() -> None:
                    print(1)
            "},
        ),
        ("middle.py", "from math import *\n__all__ = ['pi']\n"),
    ];
    assert_eq!(
        notes(&files, &[("middle.py", "from math import *", 18)]),
        [
            "input.py:4:5: `area` needs the interpreter: it reads `pi`, which `from math import *` may bind",
            "middle.py:1:1: the top level of `middle` needs the interpreter: the emitter failed on a statement in it",
        ]
    );
}

#[test]
fn notes_escape_attribute_names() {
    let files = [
        (
            "input.py",
            indoc! {r"
                import util


                def first() -> None:
                    setattr(util, 'a\nb', 1)
                    print(1)


                def second() -> None:
                    setattr(util, 'a\nb', 2)


                def computed(key: str) -> None:
                    setattr(util, key, 2)
            "},
        ),
        ("util.py", ""),
    ];
    assert_eq!(
        notes(&files, &[("input.py", "print(1)", 8)]),
        [
            r"input.py:4:5: `first` needs the interpreter: the emitter failed on a statement in it",
            r"input.py:9:5: `second` needs the interpreter: it binds `util.a\nb`, which code in the interpreter also binds",
            r"input.py:13:5: `computed` needs the interpreter: it binds `util.a\nb`, which code in the interpreter also binds",
        ]
    );
}

#[test]
fn unreachable_imports_depend_on_nothing() {
    let files = [
        (
            "input.py",
            indoc! {"
                def load() -> None:
                    return
                    from util import X


                def read() -> None:
                    from util import X
            "},
        ),
        ("util.py", "X = 1\nprint(1)\n"),
    ];
    assert_eq!(
        notes(&files, &[("util.py", "print(1)", 8)]),
        [
            "input.py:6:5: `read` needs the interpreter: it reads `X`, which code in the interpreter binds",
            "util.py:2:1: the top level of `util` needs the interpreter: the emitter failed on a statement in it",
        ]
    );
}

fn modes(source: &str, dynamic: &[(&str, usize)], blocked: &[(&str, usize, &str)]) -> Vec<String> {
    let directory = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(directory.path()).unwrap();
    testing::write(&root, &[("input.py", source)]);
    let path = root.join("input.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, Some(PythonVersion::PY312), Purpose::Inspect).unwrap();
    let program = Program::load(&db, file, path, "__main__", None);
    let mut report =
        validation::validate(&program, &db, &Classes::collect(&program), Crate::Binary)
            .err()
            .unwrap_or_default();
    report.extend(Report::from_ty(&program.modules[0].model));
    let at = |text: &str, len: usize| {
        let start = TextSize::try_from(source.find(text).unwrap()).unwrap();
        TextRange::at(start, TextSize::try_from(len).unwrap())
    };
    let dynamic: Vec<_> = dynamic
        .iter()
        .map(|&(text, len)| (0, at(text, len)))
        .collect();
    let blocked: Vec<_> = blocked
        .iter()
        .map(|&(text, len, construct)| (0, at(text, len), construct.to_owned()))
        .collect();
    super::mixed(&program, &report, &dynamic, &blocked)
        .into_iter()
        .map(|placement| {
            let name = placement
                .function
                .map_or_else(|| "<top>".to_owned(), |def| def.name.to_string());
            let mode = match placement.mode {
                Mode::Native => "native".to_owned(),
                Mode::Proven(_, construct) => format!("proven: {construct}"),
                Mode::Unproven(_, reason) => format!("unproven: {reason}"),
            };
            format!("{name}: {mode}")
        })
        .collect()
}

// Code that reads a class the top level binds, or calls a function that
// runs from source but that ty proves, still runs natively.
#[test]
fn mixed_units_run_natively_unless_unproven_or_blocked() {
    let source = indoc! {"
        class Point:
            x: int = 0


        def make() -> Point:
            return Point()


        def blocked(n: int) -> int:
            return n + 1


        def calls_blocked() -> int:
            return blocked(1)


        def unproven(n):
            return n


        def calls_unproven() -> int:
            return unproven(1)


        print(make(), calls_blocked())
    "};
    assert_eq!(
        modes(source, &[], &[("n + 1", 5, "the operation")]),
        [
            "make: native",
            "blocked: proven: the operation",
            "calls_blocked: native",
            "unproven: unproven: ty cannot prove its types",
            "calls_unproven: unproven: it calls `unproven`, which needs the interpreter",
            "<top>: native",
        ]
    );
}

// A function under an unproven decorator runs natively, but code that uses
// its name needs the interpreter with the decorator. A decorated function
// whose body calls an unproven function needs the interpreter with that call.
#[test]
fn mixed_decorated_units_fall_back_for_their_own_reasons() {
    let source = indoc! {"
        def untyped_deco(f):
            return f


        @untyped_deco
        def decorated(x: int) -> int:
            return x + 1


        def caller() -> int:
            return decorated(1)


        def unproven(n):
            return n


        @untyped_deco
        def calls_unproven(x: int) -> int:
            return unproven(x)


        def ping(n: int) -> int:
            return pong(n - 1) if n else 0


        @untyped_deco
        def pong(n: int) -> int:
            return ping(n)


        print(caller(), calls_unproven(1), ping(2))
    "};
    assert_eq!(
        modes(source, &[], &[]),
        [
            "untyped_deco: unproven: ty cannot prove its types",
            "decorated: native",
            "caller: unproven: it calls `decorated`, whose decorator needs the interpreter",
            "unproven: unproven: ty cannot prove its types",
            "calls_unproven: unproven: it calls `unproven`, which needs the interpreter",
            "ping: unproven: it calls `pong`, whose decorator needs the interpreter",
            "pong: unproven: it calls `ping`, which needs the interpreter",
            "<top>: unproven: it calls `caller`, which needs the interpreter",
        ]
    );
}

// A global that unproven code binds is still read from the live dict, so
// reading it keeps native code native.
#[test]
fn mixed_reads_do_not_spread() {
    let source = indoc! {"
        LIMIT = 10
        total = 0
        missing()


        def count(n: int) -> None:
            global total
            total = n
            missing()


        def read_limit() -> int:
            return LIMIT + 1


        def read_total() -> int:
            return total
    "};
    assert_eq!(
        modes(source, &[], &[]),
        [
            "count: unproven: ty cannot prove its types",
            "read_limit: native",
            "read_total: native",
            "<top>: unproven: ty cannot prove its types",
        ]
    );
}

#[test]
fn mixed_writes_do_not_spread() {
    let source = indoc! {"
        total = 0


        def add(n) -> None:
            global total
            total = total + n


        def reset() -> None:
            global total
            total = 0
    "};
    assert_eq!(
        modes(source, &[], &[]),
        [
            "add: unproven: ty cannot prove its types",
            "reset: native",
            "<top>: native",
        ]
    );
}

#[test]
fn units_are_top_level_functions_methods_and_top_levels() {
    let files = [
        (
            "input.py",
            indoc! {"
                import helper


                def f() -> int:
                    def inner() -> int:
                        return 1

                    return inner()


                class C:
                    def method(self) -> int:
                        return 2


                if helper.g() > 0:
                    def h() -> int:
                        return 3


                def k() -> int:
                    return f()
            "},
        ),
        (
            "helper.py",
            indoc! {"
                import other


                def g() -> int:
                    return other.VALUE
            "},
        ),
        ("other.py", "VALUE = 1\n"),
    ];
    let directory = tempfile::tempdir().unwrap();
    testing::write(directory.path(), &files);
    let path = directory.path().join("input.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, Some(PythonVersion::PY312), Purpose::Inspect).unwrap();
    let program = Program::load(&db, file, path, "__main__", None);
    let report = Report::default();
    let (units, _) = super::classify(&program, &report, &[], true, |_| true);
    assert_eq!(super::count(&program), 7);
    assert_eq!(super::count(&program), units.len());
}

// The local typing_extensions shadows a vendored stub and imports helper.
#[test]
fn counts_shadowing_modules_from_a_relative_entry() {
    let path = SystemPath::new("tests/fixtures/local_typing_extensions/app.py");
    assert_eq!(
        codegen::count_units(path, Some(PythonVersion::PY312)).unwrap(),
        3
    );
}

// A type the native emitter cannot prove sends its unit to source, and
// that spreads to callers, as an error from ty does.
#[test]
fn mixed_units_run_from_source_where_the_native_emitter_cannot_prove_a_type() {
    let source = indoc! {"
        def shaped(n: int) -> int:
            return n


        def calls_shaped() -> int:
            return shaped(1)
    "};
    assert_eq!(
        modes(source, &[("return n", 8)], &[]),
        [
            "shaped: unproven: the emitter cannot prove its types",
            "calls_shaped: unproven: it calls `shaped`, which needs the interpreter",
            "<top>: native",
        ]
    );
}

// Each method of a top-level class is a unit of its own, so one that ty
// cannot prove leaves the others native. A method binds no global, so
// calling it through an instance does not spread.
#[test]
fn mixed_methods_are_units() {
    let source = indoc! {"
        class Counter:
            def __init__(self, start: int) -> None:
                self.count = start

            def add(self, n) -> int:
                self.count += n
                return self.count

            def get(self) -> int:
                return self.count

            def get(self) -> int:
                return -self.count

            if True:
                def hidden(self) -> int:
                    return 0

            class Inner:
                def inner(self) -> int:
                    return 0


        def use(c: Counter) -> int:
            return c.get()
    "};
    // Only the `def` statements directly in the class body are methods;
    // the others run with the class body, in the top level.
    assert_eq!(
        modes(source, &[], &[]),
        [
            "__init__: native",
            "add: unproven: ty cannot prove its types",
            "get: native",
            "get: native",
            "use: native",
            "<top>: native",
        ]
    );
}

#[test]
fn checks_shadowing_modules_from_a_relative_entry() {
    let path = SystemPath::new("tests/fixtures/local_typing_extensions/app.py");
    let report = codegen::emit_rust(
        path,
        Some(PythonVersion::PY312.into()),
        OutputFormat::Concise,
        Crate::Binary,
    )
    .unwrap_err()
    .to_string();
    let notes = report
        .lines()
        .filter_map(|line| line.split_once("info[fallback] ").map(|(_, note)| note))
        .collect::<Vec<_>>();
    insta::assert_snapshot!(notes.join("\n"), @"
    the top level of `__main__` needs the interpreter: ty cannot prove its types
    the top level of `helper` needs the interpreter: a module's top level
    the top level of `typing_extensions` needs the interpreter: a module's top level
    ");
}

#[test]
fn rejects_unsupported_shadow_module_initializers() {
    let path = SystemPath::new("tests/fixtures/rejected_shadow/app.py");
    let report = codegen::emit_rust(
        path,
        Some(PythonVersion::PY312.into()),
        OutputFormat::Concise,
        Crate::Binary,
    )
    .unwrap_err()
    .to_string();
    let errors = report
        .lines()
        .filter_map(|line| line.split_once("error[").map(|(_, error)| error))
        .collect::<Vec<_>>();
    insta::assert_snapshot!(errors.join("\n"), @r#"
    unsupported-syntax] importing `typing_extensions` from outside the source root is not supported yet
    unsupported-operation] builtin `eval` is not supported yet
    "#);
}

#[test]
fn module_attributes_bound_where_only_the_interpreter_runs_still_bind() {
    for write in [
        "util.total = 2",
        "setattr(util, 'total', 2)",
        "del util.total",
        "pkg.util.total = 2",
        "alias.total = 2",
    ] {
        let source = formatdoc! {"
            from typing import TYPE_CHECKING
            import pkg.util
            import pkg.util as alias
            from pkg import util


            def writer() -> None:
                print(1)
                if not TYPE_CHECKING:
                    {write}


            def reader() -> int:
                return util.total
        "};
        let files = [
            ("input.py", source.as_str()),
            ("pkg/__init__.py", ""),
            ("pkg/util.py", "total: int = 1\n"),
        ];
        let notes = notes(&files, &[("input.py", "print(1)", 8)]);
        assert!(
            notes
                .iter()
                .any(|note| note.starts_with("input.py:13:5: `reader` needs the interpreter")),
            "{write}: {notes:#?}"
        );
    }
}

#[test]
fn writes_through_a_name_of_several_modules_bind_in_each() {
    for write in ["m.total = 2", "setattr(m, 'total', 2)"] {
        let source = formatdoc! {"
            import a
            import b
            from typing import TYPE_CHECKING


            def writer(first: bool) -> None:
                print(1)
                if not TYPE_CHECKING:
                    if first:
                        import a as m
                    else:
                        import b as m
                    {write}


            def reader_a() -> int:
                return a.total


            def reader_b() -> int:
                return b.total
        "};
        let files = [
            ("input.py", source.as_str()),
            ("a.py", "total: int = 1\n"),
            ("b.py", "total: int = 1\n"),
        ];
        let notes = notes(&files, &[("input.py", "print(1)", 8)]);
        for reader in ["reader_a", "reader_b"] {
            let needs = format!("`{reader}` needs the interpreter");
            assert!(
                notes.iter().any(|note| note.contains(&needs)),
                "{write}: {notes:#?}"
            );
        }
    }
}
