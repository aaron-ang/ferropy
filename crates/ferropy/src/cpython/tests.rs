use indoc::indoc;
use ruff_db::system::SystemPath;
use ruff_python_ast::PythonVersion;

use super::{Mixed, Mode};
use crate::analysis::{self, Purpose};
use crate::program::Program;
use crate::{codegen, testing};

// The native code of the one-module program `source` on `version`.
fn mixed(source: &str, version: PythonVersion) -> Option<Mixed> {
    let directory = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(directory.path()).unwrap();
    testing::write(&root, &[("input.py", source)]);
    let path = root.join("input.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, Some(version), Purpose::Emit).unwrap();
    let root = SystemPath::from_std_path(&root).unwrap();
    let program = Program::load(&db, file, path, "__main__", Some(root));
    codegen::mixed(&db, &program, root, version).unwrap()
}

// How each unit runs, one line each.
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

// `untyped` makes the strict gate reject the program, so it falls back.
const CONSTRUCTS: &str = indoc! {r#"
    import math

    LIMIT = 10


    def arithmetic(n: int, x: float) -> float:
        total = 0
        i = 0
        while i < n:
            if i % 3 == 0 and i != 6:
                total += i * 2
            elif not i > 7:
                total -= 1
            else:
                break
            i += 1
        else:
            total = -total
        return total / 2 + x ** 2 - math.sqrt(x)


    def objects(items: list[str], table: dict[str, int]) -> str:
        parts = []
        index = 0
        for item in items:
            index += 1
            if item in table:
                continue
            parts.append(f"{index}:{item!r:>6}")
            table[item] = len(parts)
        pair = (items[0], items[-1], items[1:3])
        return ", ".join(parts) + str(pair) + str({1, 2}) + str(0 < len(items) <= LIMIT)


    def none() -> None:
        print(10**30, b"bytes", ...)


    def twice() -> int:
        return 1


    def twice() -> int:
        return 2


    def keywords(a: int, /, b: int, c: int = 3, *, d: int, e: int = 5) -> int:
        return a + b + c + d + e


    def raises(kind: int) -> None:
        if kind == 0:
            raise ValueError("value")
        if kind == 1:
            raise RuntimeError("chained") from KeyError("cause")
        raise


    def handles(items: list[int]) -> int:
        total = 0
        for item in items:
            try:
                total += 10 // item
                if item > 5:
                    break
            except (ZeroDivisionError, KeyError) as error:
                print(error)
                continue
            else:
                total += 1
            finally:
                total -= 1
        return total


    def unpacks(items: list[str]) -> None:
        for index, item in enumerate(items):
            print(index, item)


    def untyped(x):
        return x
"#};

#[test]
fn emits_native_bodies() {
    let mixed = mixed(CONSTRUCTS, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(mixed.code);
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.arithmetic: native
    __main__.objects: native
    __main__.none: native
    __main__.twice: native
    __main__.twice: native
    __main__.keywords: native
    __main__.raises: native
    __main__.handles: native
    __main__.unpacks: proven, a loop target other than a name
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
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
