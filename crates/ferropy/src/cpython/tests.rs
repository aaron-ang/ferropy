mod arithmetic;
mod collections;
mod constants;
mod exceptions;
mod functions;
mod loops;
mod unpacking;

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
    codegen::placement(&db, &program, root, version.into(), &|_, modules| {
        Ok(vec![true; modules.len()])
    })
    .unwrap()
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
            result = 0
            try:
                result = native(1)
            except* ValueError:
                result = 1
            return result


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
    __main__.handles: native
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


        def disable(name: str) -> None:
            log = logging.getLogger(name)
            log.disabled = True


        def untyped(x):
            return x


        disable("mixed")
    "#};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.disable: native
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
    __main__.Hidden.__init__: native
    __main__.Hidden.reveal: native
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

// Generic functions and methods of generic classes read their type
// parameters from their closure. The bound of a parameter with its function's
// name has code that looks like the function's, so that function runs from
// source.
#[test]
fn places_generic_functions_and_methods() {
    let source = indoc! {"
        class Box[T]:
            def kind(self) -> object:
                return T

            def both[U](self, other: U) -> object:
                return (T, U)


        def param[T](x: T) -> object:
            return T


        def own[own: int](x: own) -> object:
            return x


        def untyped[T](x):
            return x


        print(Box().kind(), Box().both(1), param(1), own(1))
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.Box.kind: native
    __main__.Box.both: native
    __main__.param: native
    __main__.own: proven, a type parameter with its function's name
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

// Decorated functions and methods run natively: their decorators run from
// source and return the native function or a wrapper that calls it.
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
    __main__.Tools.cached: native
    __main__.Tools.stacked: native
    __main__.outside: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

// A decorated function runs natively, but code that uses its decorated name
// falls back with an unproven decorator, its own body included. A generator and an `async` function
// stay in the interpreter, whatever their decorators.
#[test]
fn places_decorated_functions() {
    let source = indoc! {r#"
        import contextlib
        import functools
        from collections.abc import Callable, Iterator
        from typing import Any, TypeVar, cast

        F = TypeVar("F", bound=Callable[..., Any])


        def untyped_deco(f):
            return f


        @functools.cache
        def cached(x: int) -> int:
            return x


        @untyped_deco
        def wrapped(x: int) -> int:
            return x


        def calls_wrapped() -> int:
            return wrapped(1)


        def typed_deco(f: F) -> F:
            return cast(F, locals)


        @typed_deco
        def itself() -> object:
            return itself()


        def rebinds(f):
            return lambda *args: 0


        @rebinds
        def recurse(n: int) -> int:
            return recurse(n - 1) if n else 0


        @contextlib.contextmanager
        def managed(x: int) -> Iterator[int]:
            yield x


        @(
            functools.cache
        )
        def parenthesized(x: int) -> int:
            return x


        @functools.cache
        async def later(x: int) -> int:
            return x


        def untyped(x):
            return x


        print(cached(1), calls_wrapped(), recurse(1), parenthesized(1))
    "#};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.untyped_deco: unproven, ty cannot prove its types
    __main__.cached: native
    __main__.wrapped: native
    __main__.calls_wrapped: unproven, it calls `wrapped`, whose decorator needs the interpreter
    __main__.typed_deco: unproven, it calls `cast`, which needs the interpreter
    __main__.itself: unproven, it calls `itself`, whose decorator needs the interpreter
    __main__.rebinds: unproven, ty cannot prove its types
    __main__.recurse: unproven, it calls `recurse`, whose decorator needs the interpreter
    __main__.managed: proven, a generator or coroutine
    __main__.parenthesized: native
    __main__.later: proven, an `async` function
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: unproven, it calls `calls_wrapped`, which needs the interpreter
    ");
}

// The parser replaces an escaped surrogate, so only the source keeps it.
#[test]
fn places_strings_that_escape_surrogates() {
    let source = indoc! {r#"
        def lone() -> str:
            return "\ud800"


        def replacement() -> str:
            return "\ufffd"


        def formatted(x: int) -> str:
            return f"\udfff{x}"


        def pair() -> str:
            return "\U0001f600"


        def untyped(x):
            return x


        print(ascii(lone()), replacement(), ascii(formatted(1)), pair())
    "#};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.lone: proven, a string that escapes a surrogate or U+FFFD
    __main__.replacement: proven, a string that escapes a surrogate or U+FFFD
    __main__.formatted: proven, a string that escapes a surrogate or U+FFFD
    __main__.pair: native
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
    __main__.called: proven, a function that reads the calling frame
    __main__.aliased: proven, a function that reads the calling frame
    __main__.shadowed: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

// A callable whose type does not tell what it runs may read the frame, and
// so may one that a body passes to a builtin. Python code runs in a frame
// of its own.
#[test]
fn places_calls_of_unknown_callables() {
    let source = indoc! {"
        import builtins
        import functools
        import logging
        import operator
        import sys
        import weakref
        from collections.abc import Callable

        logger = logging.getLogger()


        class Counter:
            def __call__(self) -> int:
                return 1


        def helper(x: int) -> int:
            return x


        @functools.lru_cache(maxsize=None)
        def cached(x: int) -> int:
            return x


        class Cache:
            @functools.cache
            def size(self, x: int) -> int:
                return x


        alias = helper
        snapshot = locals


        def callback(f: Callable[[int], int]) -> int:
            return f(1)


        def optional(f: Callable[[], object] | None) -> object:
            return f() if f is not None else None


        def partial(f: functools.partial[int]) -> int:
            return f()


        def getter(f: operator.attrgetter[int]) -> int:
            return f(1)


        def bound(f: functools.partial[int]) -> int:
            return f.__call__()


        def reference(f: weakref.ref[Counter]) -> Counter | None:
            return f()


        class Holder:
            @property
            def callback(self) -> Callable[[], object]:
                return locals


        def held(holder: Holder) -> object:
            return holder.callback()


        def aliased() -> object:
            return snapshot()


        def attribute() -> object:
            return builtins.globals()


        def frame() -> object:
            return sys._getframe()


        def logged() -> None:
            logger.info('here')


        def memoized(cache: Cache) -> int:
            return cache.size(1)


        def known(xs: list[int], counter: Counter, kind: type[Counter]) -> int:
            return alias(1) + cached(1) + counter() + kind()() + sorted(xs, key=helper)[0]


        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.Counter.__call__: native
    __main__.helper: native
    __main__.cached: native
    __main__.Cache.size: native
    __main__.callback: proven, a callable that may read the calling frame
    __main__.optional: proven, a callable that may read the calling frame
    __main__.partial: proven, a callable that may read the calling frame
    __main__.getter: native
    __main__.bound: proven, a callable that may read the calling frame
    __main__.reference: native
    __main__.Holder.callback: proven, a function that reads the calling frame
    __main__.held: proven, a callable that may read the calling frame
    __main__.aliased: proven, a function that reads the calling frame
    __main__.attribute: proven, a function that reads the calling frame
    __main__.frame: proven, a function that reads the calling frame
    __main__.logged: proven, a function that reads the calling frame
    __main__.memoized: native
    __main__.known: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

// A callable passed to a function of the standard library counts as called
// where a parameter's annotation lets the function call it.
#[test]
fn places_calls_that_pass_unknown_callables() {
    let source = indoc! {"
        import contextvars
        import enum
        import functools
        import json
        import operator
        from collections.abc import Callable
        from decimal import Decimal
        from pathlib import Path


        class Color(enum.Enum):
            RED = 1


        class Name:
            def __init__(self, text: str) -> None:
                self.text = text

            def rank(self, text: str) -> int:
                return len(text)


        def forward(callback: Callable[[], object]) -> Callable[[], object]:
            return callback


        def key(xs: list[int], f: Callable[[int], int]) -> list[int]:
            return sorted(xs, key=f)


        def passed(f: Callable[[], object]) -> object:
            return forward(f)


        def stored(fs: list[Callable[[], object]], f: Callable[[], object]) -> None:
            fs.append(f)


        def described(f: Callable[[], object], fs: dict[str, Callable[[], object]]) -> str:
            fs.setdefault('f', f)
            return repr(f) if callable(f) else ''


        def mapped(f: Callable[[int], int], xs: list[int]) -> list[int]:
            return list(map(f, xs))


        def printed(f: Callable[[int], int]) -> None:
            print(f, isinstance(f, int))


        def first(pairs: list[tuple[int, int]]) -> tuple[int, int]:
            return min(pairs, key=operator.itemgetter(1))


        def ordered(xs: list[int], f: Callable[[int], int] | None) -> list[int]:
            return sorted(xs, key=f)


        def called(context: contextvars.Context, f: Callable[[], object]) -> object:
            return context.run(operator.call, f)


        def keyword(context: contextvars.Context, xs: list[int], f: Callable[[int], int]) -> None:
            context.run(xs.sort, key=f)


        def chosen(context: contextvars.Context, f: Callable[[], object], now: bool) -> object:
            return context.run(operator.call if now else functools.partial, f)


        def unbound(fs: list[functools.partial[int]]) -> list[int]:
            return list(map(functools.partial.__call__, fs))


        def subclass(
            context: contextvars.Context, kind: type[map[int]], f: Callable[[int], int]
        ) -> object:
            return next(context.run(kind, f, [1]))


        def nested(context: contextvars.Context, f: Callable[[], object]) -> object:
            return context.run(operator.call.__call__, f)


        def classes(xs: list[str], ns: list[int]) -> int:
            made = [len(list(map(str, ns))), len(list(map(Decimal, xs))), len(list(map(Path, xs)))]
            return sum(made) + len(list(map(Color, ns))) + len(list(map(Name, xs)))


        def functions(rows: list[list[int]]) -> list[str]:
            print(list(map(max, rows)), list(map(sorted, rows)))
            return list(map(json.dumps, rows))


        def reduced(xs: list[int]) -> int:
            return functools.reduce(operator.add, xs)


        def keys(name: Name, xs: list[str]) -> list[str]:
            return sorted(sorted(sorted(xs, key=len), key=str.lower), key=name.rank)


        def dumped(xs: list[int]) -> str:
            return json.dumps(xs) + json.dumps('a') + json.dumps(None) if xs else json.dumps(xs)


        def inspected(x: object, kind: type) -> bool:
            return isinstance(x, type) and issubclass(x, Exception) and issubclass(kind, int)


        def instance(x: object, kind: type) -> bool:
            return isinstance(x, kind)


        def built(xs: list[str]) -> list[int]:
            return list(map(int, xs)) + sorted(map(len, xs), key=operator.neg)


        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.Name.__init__: native
    __main__.Name.rank: native
    __main__.forward: native
    __main__.key: proven, a callable that may read the calling frame
    __main__.passed: native
    __main__.stored: native
    __main__.described: native
    __main__.mapped: proven, a callable that may read the calling frame
    __main__.printed: native
    __main__.first: native
    __main__.ordered: proven, a callable that may read the calling frame
    __main__.called: proven, a callable that may read the calling frame
    __main__.keyword: proven, a callable that may read the calling frame
    __main__.chosen: proven, a callable that may read the calling frame
    __main__.unbound: proven, a callable that may read the calling frame
    __main__.subclass: proven, a callable that may read the calling frame
    __main__.nested: proven, a callable that may read the calling frame
    __main__.classes: native
    __main__.functions: native
    __main__.reduced: native
    __main__.keys: native
    __main__.dumped: native
    __main__.inspected: native
    __main__.instance: native
    __main__.built: native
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
    __main__.Tools.bare: proven, a function that reads the calling frame
    __main__.Tools.aliased: proven, a function that reads the calling frame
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
    __main__.Tools.bare: proven, a function that reads the calling frame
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
