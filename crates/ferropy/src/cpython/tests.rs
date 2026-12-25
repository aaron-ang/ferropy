mod arithmetic;
mod collections;
mod constants;
mod exceptions;
mod functions;
mod loops;

use indoc::indoc;
use ruff_db::system::SystemPath;
use ruff_python_ast::PythonVersion;

use super::{Mixed, Mode};
use crate::analysis::{self, Purpose};
use crate::program::Program;
use crate::{codegen, testing};

fn mixed(source: &str, version: PythonVersion) -> Option<Mixed> {
    let directory = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(directory.path()).unwrap();
    testing::write(&root, &[("input.py", source)]);
    let path = root.join("input.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, Some(version), Purpose::Emit).unwrap();
    let root = SystemPath::from_std_path(&root).unwrap();
    let program = Program::load(&db, file, path, "__main__", Some(root));
    codegen::mixed(&db, &program, root, version.into()).unwrap()
}

fn modes(mixed: &Mixed) -> String {
    mixed
        .modes
        .iter()
        .map(|(name, mode)| match mode {
            Mode::Native => format!("{name}: native\n"),
            Mode::Proven(_, construct) => format!("{name}: proven, {construct}\n"),
            Mode::Unproven(_, reason) => format!("{name}: unproven, {reason}\n"),
        })
        .collect()
}

#[test]
fn places_units() {
    let source = indoc! {"
        def native(x: int) -> int:
            return x + 1


        def handles() -> int:
            try:
                return native(1)
            except* ValueError:
                return 0


        def nested() -> int:
            def inner() -> int:
                return 1
            return inner()


        def untyped(x):
            return x


        def calls_untyped() -> None:
            print(untyped(1))


        print(native(1))
    "};
    let mixed = mixed(source, PythonVersion::PY312).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.native: native
    __main__.handles: proven, an `except*` clause
    __main__.nested: proven, a nested function
    __main__.untyped: unproven, ty cannot prove its types
    __main__.calls_untyped: unproven, it calls `untyped`, which needs the interpreter
    the top level of `__main__`: proven, a module's top level
    ");
    // Python 3.11 cannot give functions native bodies.
    assert!(self::mixed(source, PythonVersion::PY311).is_none());
}

// The runtime emitter has no Rust type for a `Logger`, so it fails on the
// statements that use one, but native code holds it as an object.
#[test]
fn places_units_the_runtime_emitter_cannot_emit() {
    let source = indoc! {r#"
        import logging


        def warn(message: str) -> None:
            log = logging.getLogger("mixed")
            log.warning(message)


        def untyped(x):
            return x


        warn("careful")
    "#};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.warn: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

#[test]
fn places_methods() {
    let mixed = mixed(
        include_str!("../../tests/fixtures/classes.py"),
        PythonVersion::PY314,
    )
    .unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.Counter.__init__: native
    __main__.Counter.add: native
    __main__.Counter.twice: native
    __main__.Counter.ratio: native
    __main__.Counter.describe: native
    __main__.Counter.boost: native
    __main__.Doubling.add: native
    __main__.Doubling.__repr__: native
    __main__.Hidden.__init__: proven, a private name in a method
    __main__.Hidden.reveal: proven, a private name in a method
    __main__.Child.__init__: native
    __main__.Child.add: native
    __main__.Child.name: native
    __main__.Child.make: native
    __main__.Child.missing: native
    __main__.Tools.double: native
    __main__.Tools.make: native
    __main__.Tools.early: native
    __main__.Tools.early_super: native
    __main__.Odd.bump: native
    __main__.main: native
    __main__.finish: native
    the top level of `__main__`: proven, a module's top level
    ");
}

// A generic class's methods read its type parameters from a scope of
// their own, which native code does not have.
#[test]
fn places_methods_of_generic_classes() {
    let source = indoc! {"
        class Box[T]:
            def kind(self) -> object:
                return T


        class Plain:
            def kind(self) -> int:
                return 1


        def untyped(x):
            return x


        print(Box().kind(), Plain().kind())
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.Box.kind: proven, a method of a generic class
    __main__.Plain.kind: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

// A method may be a builtin `staticmethod` or `classmethod`, whose
// descriptor calls the function as it is. Other decorators run from
// source.
#[test]
fn places_static_and_class_methods() {
    let source = indoc! {"
        import functools


        class Tools:
            @staticmethod
            def static(x: int) -> int:
                return x

            @classmethod
            def build(cls) -> object:
                return cls()

            @functools.cache
            def cached(self) -> int:
                return 1

            @staticmethod
            @functools.cache
            def stacked(x: int) -> int:
                return x


        @staticmethod
        def outside(x: int) -> int:
            return x


        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.Tools.static: native
    __main__.Tools.build: native
    __main__.Tools.cached: proven, a decorated function
    __main__.Tools.stacked: proven, a decorated function
    __main__.outside: proven, a decorated function
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

// A builtin that reads the frame would read the frame of the native body's
// caller, whether the body calls it or another call does later.
#[test]
fn places_uses_of_frame_builtins() {
    let source = indoc! {"
        def called() -> object:
            return locals()


        def aliased() -> object:
            f = locals
            return f()


        def shadowed(locals: int) -> int:
            return locals


        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.called: proven, a builtin that reads the calling frame
    __main__.aliased: proven, a builtin that reads the calling frame
    __main__.shadowed: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

// `super()` runs natively where `CPython` compiles it to read the
// method's `__class__` cell and first argument. `super()` alone reads the
// calling frame.
#[test]
fn places_super_and_class_cells() {
    let source = indoc! {"
        class Base:
            def size(self) -> int:
                return 1


        class Tools(Base):
            def chained(self) -> int:
                return super().size() + super(Tools, self).size()

            def named(self) -> str:
                return __class__.__name__

            def bare(self) -> object:
                return super()

            def aliased(self) -> object:
                s = super
                return s()

            def unbound(self) -> int:
                del self
                return super().size()

            def rebinds(self) -> int:
                __class__ = 1
                return __class__


        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.Base.size: native
    __main__.Tools.chained: native
    __main__.Tools.named: native
    __main__.Tools.bare: proven, a builtin that reads the calling frame
    __main__.Tools.aliased: proven, a builtin that reads the calling frame
    __main__.Tools.unbound: proven, unbinding the first parameter of a method that calls `super()`
    __main__.Tools.rebinds: proven, a binding of `super` or `__class__` in a method
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

// A module whose own scope names `super` compiles `super().attr` to a call
// that reads the frame, and `super(class, instance).attr` to a call and an
// attribute.
#[test]
fn places_super_where_the_module_names_it() {
    let source = indoc! {"
        class Base:
            def size(self) -> int:
                return 1


        class Tools(Base):
            def bare(self) -> int:
                return super().size()

            def explicit(self) -> int:
                return super(Tools, self).size()


        def untyped(x):
            return x


        print(isinstance(Tools(), super))
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.Base.size: native
    __main__.Tools.bare: proven, a builtin that reads the calling frame
    __main__.Tools.explicit: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

#[test]
fn placement_notes_fixture_matches_build_counts() {
    let mixed = mixed(
        include_str!("../../tests/fixtures/mixed_placement.py"),
        PythonVersion::PY314,
    )
    .unwrap();
    assert_eq!(mixed.run_from_source(), (2, 4));
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.Example.native: native
    __main__.Example.source: unproven, ty cannot prove its types
    __main__.native: native
    the top level of `__main__`: proven, a module's top level
    ");
}
