//! Type aliases, which name types in annotations and have no value.

use indoc::indoc;

use crate::{differential, support};

#[test]
fn imported_aliases_name_annotations() {
    differential::compare([
        (
            "input.py",
            indoc! {"
                from typing import TYPE_CHECKING

                from mod_b import X
                from mod_b import Y as YY
                from mod_a import C, N
                from mod_a import N as Count

                if TYPE_CHECKING:
                    from mod_a import K


                def take(c: X) -> int:
                    return c.get()


                def lengths(ys: YY) -> int:
                    return len(ys)


                def widen(k: 'K') -> int:
                    if k is None:
                        return 0
                    return k


                def add(n: N, m: Count) -> int:
                    return n + m


                def through_module(v: int) -> int:
                    import mod_a

                    c: mod_a.X = mod_a.C(v)
                    return take(c)


                print(take(C(4)), lengths([]), widen(None), widen(5), through_module(7), add(1, 2))
            "},
        ),
        (
            "mod_a.py",
            indoc! {"
                from typing import TypeAlias


                class C:
                    def __init__(self, v: int) -> None:
                        self.v = v

                    def get(self) -> int:
                        return self.v


                X = C
                Y: TypeAlias = 'list[C]'
                K = int | None
                N = int
            "},
        ),
        ("mod_b.py", "from mod_a import X, Y\n"),
    ]);
}

#[test]
fn aliases_name_types_in_modules_that_import_each_other() {
    differential::compare([
        (
            "input.py",
            indoc! {"
                import mod_c
                import mod_d
                from mod_c import A

                print(mod_c.count([A(), A()]), mod_d.total([1, 2]))
            "},
        ),
        (
            "mod_c.py",
            indoc! {"
                from typing import TypeAlias


                class A:
                    def name(self) -> str:
                        return 'A'


                AA: TypeAlias = 'list[A]'


                def count(xs: AA) -> int:
                    from mod_d import BB

                    return len(xs) + BB
            "},
        ),
        (
            "mod_d.py",
            indoc! {"
                from typing import TypeAlias

                BB = 2
                BA: TypeAlias = 'list[int]'


                def total(xs: BA) -> int:
                    from mod_c import AA

                    def inner(a: AA) -> int:
                        return len(a)

                    return len(xs) + inner([])
            "},
        ),
    ]);
}

#[test]
fn aliases_name_container_parameters_and_defaults() {
    differential::compare(indoc! {"
        from typing import TypeAlias


        Key = str
        Table = dict[Key, int]
        Pair = tuple[int, int]
        Opt = int | None
        Rows = list[Table]


        class Holder:
            key: Key

            def __init__(self) -> None:
                self.key = 'a'

            def lookup(self, table: Table, k: Key = 'a') -> int:
                return table[k]


        def shift(p: Pair, o: Opt = None) -> Pair:
            if o is None:
                return p
            return (p[0] + o, p[1])


        def keys(items: list[Key]) -> str:
            out = ''
            for s in items:
                out += s
            return out


        def has(s: set[Key], d: dict[Key, int]) -> bool:
            return 'a' in s and d['a'] == 1


        def count(rows: Rows) -> int:
            return len(rows)


        t: Table = {}
        t['a'] = 1
        k1: Key = 'b'
        k2: Key = 'a'
        print(Holder().lookup(t), Holder().key, shift((1, 2)), shift((1, 2), 3))
        print(keys(['x', 'y']), has({'a'}, {'a': 1}), count([t]), k1 == k2, sorted([k1, k2]))
    "});
}

#[test]
fn aliases_name_callables_and_literals() {
    differential::compare(indoc! {"
        from collections.abc import Callable
        from typing import Literal, TypeAlias

        Fn: TypeAlias = Callable[[int], int]
        Mode = Literal['a', 'b']


        def square(v: int) -> int:
            return v * v


        def apply(f: Fn, v: int, m: Mode) -> int:
            return f(v) + len(m)


        print(apply(square, 3, 'a'))
    "});
}

#[test]
fn aliases_shadowed_by_parameters_and_loops() {
    differential::compare(indoc! {"
        X = int


        def g(X: int) -> int:
            return X + 1


        for X in [1, 2]:
            print(X)
        print(g(1))
    "});
}

#[test]
fn values_of_recursive_types_are_hashable() {
    differential::compare_since(
        "3.12",
        indoc! {"
            type Nested = int | tuple[Nested, ...]


            def make() -> Nested:
                return (1, (2, 3))


            print({make(): 1}, len({make()}))
        "},
    );
}

#[test]
fn recursive_aliases_can_pass_on_their_type_parameters() {
    differential::compare_since(
        "3.12",
        indoc! {"
            type Up[T] = list[T]
            type Swap[A, B] = A | list[Swap[B, A]] | tuple[Swap[int, 'A'], ...]


            def show(x: Swap[str, int], y: Up[list[int]]) -> None:
                print(x, y)


            show('a', [[1]])
        "},
    );
}

#[test]
fn aliases_name_recursive_and_generic_types() {
    differential::compare_since(
        "3.12",
        indoc! {"
            from collections.abc import Iterator
            from typing import TypeVar

            T = TypeVar('T')
            type G = Iterator[int]
            type Pair[S] = tuple[S, S]
            type Tree = int | list[Tree]
            type Pending = list[Done]
            type Done = int
            type Box[U] = list[U]
            Legacy = list[T]


            def gen(n: int) -> G:
                i = 0
                while i < n:
                    yield i
                    i += 1


            def pair(x: int) -> Pair[int]:
                return (x, x)


            def depth(t: Tree) -> int:
                if isinstance(t, int):
                    return 0
                return 1 + max((depth(c) for c in t), default=0)


            def kind(t: Tree) -> str:
                match t:
                    case int():
                        return 'leaf'
                    case list():
                        return 'node'


            def same[V: Done](v: V) -> V:
                return v


            def first(xs: Box[int], ys: Legacy[str], p: Pending) -> int:
                return xs[0] + len(ys) + len(p)


            print([v for v in gen(3)], pair(2), depth([1, [2, 3]]), kind(1), kind([]))
            print(first([4], ['a'], [1]), same(3))
        "},
    );
}

#[test]
fn rejects_alias_reads_once_each() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import TypeAlias

        class C: pass
        X = int
        Y: TypeAlias = 'C'
        type Z = int
        print(X('3'))
        print(Y)
        print(X(1), isinstance(3, X), Z.__name__)
    "}), @"
    input.py:8:7: error[unsupported-syntax] a type alias used as a value is not supported
    input.py:9:31: error[unsupported-syntax] a type alias used as a value is not supported
    ");
}

#[test]
fn rejects_alias_read_through_module_or_import() {
    insta::assert_snapshot!(differential::rejected([
        ("input.py", "import mod_a\nfrom mod_a import Y\nprint(mod_a.X, Y)\n"),
        ("mod_a.py", "from typing import TypeAlias\nclass C: pass\nX = C\nY: TypeAlias = 'C'\n"),
    ]), @"input.py:3:16: error[unsupported-syntax] a type alias used as a value is not supported");
}

#[test]
fn rejects_alias_as_base_callee_pattern_or_isinstance_class() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import TypeAlias

        class C:
            pass
        X = C
        Z: TypeAlias = int | str


        class D(X):
            pass


        N = int


        def f(v: int) -> int:
            match v:
                case N():
                    return 1
                case _:
                    return 0


        print(X(), isinstance(3, Z), f(3))
    "}), @"input.py:24:26: error[unsupported-syntax] a type alias used as a value is not supported");
}

#[test]
fn rejects_alias_in_a_block_a_class_or_a_function() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        if len('a') > 0:
            Q = int


        def f() -> int:
            type T = int
            return 1


        print(f())
    "}), @"input.py:6:10: error[unsupported-syntax] type variable or alias declared in a block, a class or a function is not supported");
}

#[test]
fn rejects_alias_whose_value_runs_code_or_deleting_it() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Annotated


        def k() -> int:
            return 1


        E = Annotated[int, k()]
        X = list[int]
        del X
    "}), @"
    input.py:8:5: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:10:5: error[unsupported-syntax] deleting the function, import, type variable or type alias `X` is not supported
    ");
}

// From 3.14 annotations are evaluated lazily, so the read after the `def`
// succeeds like it does in CPython.
#[test]
fn aliases_read_after_their_def_on_later_releases() {
    differential::compare_since(
        "3.14",
        indoc! {"
            def f(x: Later) -> int:
                return x


            Later = int
            print(f(1))
        "},
    );
}

// Before 3.14 the annotation raises NameError at the `def`, which the strict
// gate rejects.
#[test]
fn rejects_alias_read_before_it_is_bound_on_eager_annotations() {
    insta::assert_snapshot!(support::errors(&support::rejection(
        indoc! {"
            def f(x: Later) -> int:
                return x


            Later = int
            print(f(1))
        "},
        &["--output-format", "concise", "--python-version", "3.11"],
    )), @"
    input.py:1:10: error[dynamic-type] `Later` has type Unknown
    input.py:1:10: error[unresolved-reference] Name `Later` used when not defined
    ");
}

#[test]
fn rejects_alias_read_before_it_is_bound() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        X = Y
        Y = int


        def f(x: X) -> int:
            return 1


        print(f(1))
    "}), @"
    input.py:1:5: error[unresolved-reference] Name `Y` used when not defined
    input.py:5:10: error[dynamic-type] `X` has type Unknown
    ");
}

#[test]
fn rebound_names_print_their_value() {
    differential::compare(indoc! {"
        X = int
        X = 3
        print(X)
    "});
}

#[test]
fn rejects_alias_bound_after_a_value_before_annotations_read_it() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        X = 3
        X = int


        def f(x: X) -> X:
            return x


        print(f(1))
    "}), @"
    input.py:5:10: error[dynamic-type] `X` has type Unknown | int
    input.py:5:10: error[invalid-type-form] Variable of type `Literal[3]` is not allowed in a parameter annotation
    input.py:5:16: error[dynamic-type] `X` has type Unknown | int
    input.py:5:16: error[invalid-type-form] Variable of type `Literal[3]` is not allowed in a return type annotation
    input.py:9:7: error[dynamic-type] `f(1)` has type Unknown | int
    ");
}

#[test]
fn rejects_alias_rebound_to_a_value_before_annotations_read_it() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        X = int


        def f(x: X) -> X:
            return x


        X = 3
        print(f(1))
    "}), @"
    input.py:4:10: error[dynamic-type] `X` has type int | Unknown
    input.py:4:10: error[invalid-type-form] Variable of type `Literal[3]` is not allowed in a parameter annotation
    input.py:4:16: error[dynamic-type] `X` has type int | Unknown
    input.py:4:16: error[invalid-type-form] Variable of type `Literal[3]` is not allowed in a return type annotation
    input.py:9:7: error[dynamic-type] `f(1)` has type int | Unknown
    ");
}

#[test]
fn a_variable_rebound_to_a_class_holds_it() {
    differential::compare(indoc! {"
        X = 3
        X = int
        print(X)
    "});
}

#[test]
fn a_value_replaces_a_class_on_some_paths() {
    differential::compare(indoc! {"
        X = int
        if len('a') > 0:
            X = 3
        print(X)
    "});
}

#[test]
fn aliases_name_container_items_and_attributes() {
    differential::compare_since(
        "3.12",
        indoc! {r#"
        from collections.abc import Callable
        type A = int | str
        type I = int
        type P = tuple[int, str]
        type LI = list[I]
        type F = Callable[[I], I]
        class C:
            v: A
            w: LI
            def __init__(self, v: A, w: LI) -> None:
                self.v = v
                self.w = w
        def srt(xs: list[A], ys: list[P], zs: dict[I, LI]) -> None:
            print(sorted(ys), sorted(zs), max(ys))
            for k, v in zs.items():
                print(k + 1, sorted(v), v[0] + 1)
            for a, b in ys:
                print(a + 1, b + "x")
            print([x + 1 for y in zs.values() for x in y])
        def one(xs: list[A]) -> None:
            print(sorted(xs))
        def fs(f: F, gs: list[F]) -> None:
            print(f(1) + 1, gs[0](2) + 1)
        def opt(xs: list[I | None], m: dict[str, A | None]) -> None:
            for x in xs:
                if x is not None:
                    print(x + 1)
            v = m["a"]
            if isinstance(v, int):
                print(v + 1)
        srt([1], [(2, "b"), (1, "a")], {2: [3, 1]})
        one([2, 1])
        fs(lambda x: x + 1, [lambda x: -x])
        opt([1, None], {"a": 4})
        c = C(1, [3, 1])
        held = c.v
        if isinstance(held, int):
            print(held + 1)
        c.w.append(5)
        print(sorted(c.w), c.w[0] + 1)
        class Optional:
            v: A | None
            def __init__(self) -> None:
                self.v = 1
        def attribute(x: Optional) -> None:
            v = x.v
            print(v)
        attribute(Optional())
    "#},
    );
}

#[test]
fn rejects_stale_values_whose_type_is_an_alias_in_a_union() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        type Lists = list[int] | list[str]


        class Box:
            def __init__(self) -> None:
                self.lists: Lists | None = None


        def attribute(x: Box) -> None:
            x.lists = [1]
            print(x.lists[0] + 1)


        def item(m: dict[str, Lists | None]) -> None:
            m["a"] = [1]
            print(m["a"][0] + 1)


        attribute(Box())
        item({})
    "#}), @"
    input.py:11:11: error[unsupported-operation] narrowing the attribute `lists`, which other code can change, without first storing it in a local variable is not supported
    input.py:16:11: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    ");
}

#[test]
fn aliases_match_and_raise_exceptions() {
    differential::compare_since(
        "3.12",
        indoc! {r#"
        from typing import TypeAlias
        class AppError(Exception):
            def __init__(self, code: int) -> None:
                super().__init__(f"code {code}")
                self.code = code
        class Sub(AppError):
            pass
        Err = AppError
        Any2: TypeAlias = AppError | ValueError
        type Lazy = AppError
        type Maybe = AppError | None
        def show(e: Err, l: Lazy, m: Maybe, a: Any2) -> int:
            print(e, l, m, a, e.args)
            return e.code + l.code + (0 if m is None else m.code)
        def run(e: Any2) -> None:
            raise e
        def errs(es: list[Lazy]) -> list[Lazy]:
            return sorted(es, key=lambda e: e.code)
        print(show(AppError(1), Sub(2), None, ValueError("v")))
        try:
            run(Sub(3))
        except AppError as e:
            f: Err = e
            print(f.code, f)
        print([e.code for e in errs([AppError(5), Sub(4)])])
        m: Maybe = AppError(9)
        if isinstance(m, AppError):
            print(m.code)
    "#},
    );
}

#[test]
fn aliases_name_exception_classes() {
    differential::compare(indoc! {r#"
        class AppError(Exception):
            pass


        Err = AppError
        V = ValueError

        try:
            raise Err("a")
        except (V, Err):
            print("caught")
    "#});
}

#[test]
fn aliases_name_exception_groups() {
    differential::compare(indoc! {r#"
        from typing import TypeAlias

        Errors: TypeAlias = ExceptionGroup[ValueError]
        Failure: TypeAlias = ExceptionGroup[ValueError] | KeyError


        def fail(error: Failure) -> None:
            raise error


        def show(errors: Errors) -> None:
            print(errors.message, errors.exceptions)
            try:
                fail(errors)
            except* ValueError as group:
                print(group.message, len(group.exceptions))


        show(ExceptionGroup("m", [ValueError("a"), ValueError("b")]))
        try:
            fail(KeyError("k"))
        except KeyError as error:
            print(repr(error))
    "#});
}

#[test]
fn subclasses_a_base_class_through_an_alias_of_a_group() {
    differential::compare(indoc! {r#"
        Group = ExceptionGroup


        class Errors(Group):
            pass


        err = Errors("batch", [ValueError("a"), TypeError("b")])
        print(type(err).__name__, err.message, len(err.exceptions), isinstance(err, Group))
    "#});
}

#[test]
fn annotated_metadata_of_literals() {
    differential::compare_since(
        "3.12",
        indoc! {r#"
        from typing import Annotated, Literal, TypeAlias
        import typing
        A = Annotated[int, 1, "a", -2, None, b"b", 1.5, ..., True]
        B: TypeAlias = typing.Annotated[list[int], ("a", 1)]
        D = dict[str, Annotated[int, "deep"]]
        type L = Annotated[int, (1, (2, "b"))]
        M = Literal[1, "a"]
        U = int | None
        def f(a: A, b: B, d: D, l: L, m: M, u: U) -> None:
            print(a, b, d, l, m, u)
        f(1, [2], {"a": 1}, 3, "a", None)
        E = A | Annotated[int, 1, "a"]
        def g(e: E) -> None:
            print(e)
        g(1)
    "#},
    );
}

#[test]
fn rejects_annotated_metadata_other_than_literals() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import Annotated


        class Marker:
            pass


        class Box[T]:
            pass


        marker = Marker()
        A = Annotated[int, marker]
        B = list[Annotated[int, 1, Marker()]]
        C = Annotated[int, (1, int)] | None
        D = Annotated[int, 1 / 0]
        E = Annotated[int, f"{marker}"]
        F = (list[int],)[0]


        class Child(Box[Annotated[int, marker]]):
            pass


        # A nested function keeps the variables that its annotations name, even
        # where Python defers them.
        def outer() -> None:
            kept = Marker()

            def inner(x: Annotated[int, kept]) -> None:
                y: Annotated[int, kept] = x
                print(y)

            inner(1)
    "#}), @"
    input.py:13:5: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:14:5: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:15:5: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:16:5: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:17:5: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:18:5: error[unsupported-syntax] type alias `F` whose value runs code is not supported
    input.py:21:17: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:30:18: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    ");
}

// A cycle through a function records what the alias binds in module state,
// which later holds the value.
#[test]
fn value_replaces_alias_in_modules_that_import_each_other() {
    differential::compare(support::Program::from([
        (
            "input.py",
            indoc! {"
                import a
                a.go()
            "},
        ),
        (
            "a.py",
            indoc! {r#"
                import b
                X = int
                X = 3
                def go() -> None:
                    b.f()
                    print("go")
                print(X)
            "#},
        ),
        (
            "b.py",
            indoc! {r#"
                def f() -> None:
                    import a
                    print("f")
            "#},
        ),
    ]));
}

#[test]
fn a_cycle_reads_a_class_before_another_replaces_it() {
    differential::compare([
        ("input.py", "import a\na.go()\n"),
        (
            "a.py",
            indoc! {"
                import b
                X = int
                b.f()
                X = str
                def go() -> None:
                    b.f()
            "},
        ),
        (
            "b.py",
            indoc! {"
                def f() -> None:
                    import a
                    print(a.X)
            "},
        ),
    ]);
}

#[test]
fn aliases_that_replace_aliases() {
    differential::compare([
        (
            "input.py",
            indoc! {"
                from lib import A
                from lib import A

                X = int
                X = str
                Y = list[X]
                B = list[A]
                print('done')
            "},
        ),
        ("lib.py", "A = int\n"),
    ]);
}

#[test]
fn aliases_of_object_and_of_classes_with_text_and_equality() {
    differential::compare_since("3.12", include_str!("../fixtures/alias_objects.py"));
}

#[test]
fn aliases_of_functions_compare_by_identity() {
    differential::compare_since(
        "3.12",
        indoc! {"
        from collections.abc import Callable

        type Fn = Callable[[int], int]
        type OrFn = int | Fn


        def f(n: int) -> int:
            return n


        def g(n: int) -> int:
            return n


        def same(a: Fn, b: Fn) -> bool:
            return a == b


        def either(a: OrFn, b: OrFn) -> bool:
            return a == b


        fs: list[Fn] = [f]
        print(f in fs, g in fs, same(f, f), same(f, g))
        print(either(f, 1), either(1, 1), either(f, f))
    "},
    );
}

// An attribute that can hold a function binds it, whatever name its type has.
#[test]
fn rejects_reading_an_alias_that_can_be_a_function_through_an_object() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable
        from typing import TypeAlias

        type Anything = object
        type Fn = Callable[[int], int]
        Maybe: TypeAlias = 'int | Fn'


        def one(n: int) -> int:
            return n


        def pick() -> Anything:
            return 1


        def choose() -> Maybe:
            return 1


        class Holder:
            made: Anything = pick()
            held: Fn = one
            maybe: Maybe = choose()
            number: Anything = 1

            def show(self) -> None:
                print(self.made, self.held, self.maybe, self.number)
    "}), @"
    input.py:28:15: error[unsupported-syntax] reading `made`, which a class can set to a function, through an object is not supported yet
    input.py:28:26: error[unsupported-syntax] reading `held`, which a class can set to a function, through an object is not supported yet
    input.py:28:37: error[unsupported-syntax] reading `maybe`, which a class can set to a function, through an object is not supported yet
    ");
}

#[test]
fn rejects_alias_of_a_name_that_a_module_binds_in_a_block() {
    insta::assert_snapshot!(differential::rejected([
        ("input.py", "import lib\nX = lib.C\nY = lib.N\ntype Z = lib.C\nx: Y = 1\nprint(x)\n"),
        ("lib.py", "import other\nif other.flag():\n    from other import C, N\n"),
        ("other.py", "class C: pass\nN = int\ndef flag() -> bool:\n    return False\n"),
    ]), @"
    input.py:2:5: error[unsupported-operation] reading `C`, which `lib` binds in a block is not supported
    input.py:3:5: error[unsupported-operation] reading `N`, which `lib` binds in a block is not supported
    ");
}

#[test]
fn aliases_of_program_exception_classes_name_the_class() {
    differential::compare_error(indoc! {r#"
        class AppError(Exception):
            kind = "app"

            def __init__(self, code: int = 0, *, tag: str = "t") -> None:
                super().__init__(f"code {code}")
                self.code = code
                self.tag = tag

            @classmethod
            def make(cls, code: int) -> "AppError":
                return cls(code)


        class Sub(AppError):
            pass


        Err = AppError
        Err2 = Err


        def show(x: Exception) -> None:
            match x:
                case Err(code=1):
                    print("code one")
                case Err():
                    print("app", x.args)
                case _:
                    print("other")


        try:
            raise Err(1)
        except Err as e:
            print(repr(e), e.args, e.code, e.kind, Err.kind)
        try:
            raise Err2(2, tag="x") from ValueError("cause")
        except (Err2, KeyError) as e:
            print(repr(e), e.args, e.__cause__)
        print(Err.make(3).code, isinstance(Sub(4), Err), isinstance(3, (Err, int)))
        show(Err(1))
        show(Err2(2))
        show(ValueError("v"))
        print(Err.kind, Sub.kind, Err2.make(5).code)


        def bare() -> None:
            try:
                raise Err
            except Err as e:
                print("bare", e.args)


        bare()
        raise Err(9)
    "#});
}

#[test]
fn aliases_of_program_plain_classes_name_the_class() {
    differential::compare(indoc! {r#"
        class Plain:
            def __init__(self, n: int) -> None:
                self.n = n

            def double(self) -> int:
                return self.n * 2


        P = Plain


        class Child(P):
            pass


        def pattern(v: Plain | int) -> str:
            match v:
                case P(n=2):
                    return "two"
                case _:
                    return "other"


        print(P(3).double(), isinstance(Child(2), P), pattern(P(2)), pattern(3))
    "#});
}

#[test]
fn aliases_of_program_classes_read_when_bound() {
    differential::compare(indoc! {r#"
        class AppError(Exception):
            pass


        def early() -> None:
            raise Err(1)


        try:
            early()
        except NameError:
            print("NameError")


        Err = AppError


        def later() -> None:
            try:
                raise Err(2)
            except Err as e:
                print("late", repr(e))


        def handles(fails: bool) -> None:
            try:
                if fails:
                    raise KeyError(1)
                print("no error")
            except Late:
                print("unreached")


        later()
        handles(False)
        try:
            handles(True)
        except NameError as e:
            print(e)
        Late = AppError
        try:
            handles(True)
        except KeyError as e:
            print(repr(e))


        class Other(Exception):
            pass


        def shadowed(Err: int) -> int:
            return Err + 1


        def local() -> int:
            Err = 7
            return Err


        try:
            raise AppError(1)
        except Err as e:
            print(shadowed(2), local(), repr(e))
    "#});
}

#[test]
fn aliases_of_program_classes_cross_modules() {
    differential::compare_error([
        (
            "input.py",
            indoc! {"
                import lib
                import mid
                from lib import Err
                from lib import Err as E
                from mid import Again


                def f() -> None:
                    try:
                        raise E(3)
                    except Err as e:
                        print('lib', e.code)
                    try:
                        raise lib.Err(4)
                    except lib.Err as g:
                        print('attr', g.code)
                    try:
                        raise Again(5)
                    except Again as h:
                        print('again', h.code, repr(h))


                f()
                print(isinstance(E(1), mid.Again))
                raise lib.Err(6)
            "},
        ),
        (
            "lib.py",
            indoc! {"
                class AppError(Exception):
                    def __init__(self, code: int = 0) -> None:
                        super().__init__(f'code {code}')
                        self.code = code


                Err = AppError
            "},
        ),
        (
            "mid.py",
            indoc! {"
                from lib import Err
                from lib import Err as Renamed
                import lib

                Again = Renamed
            "},
        ),
    ]);
}

#[test]
fn aliases_of_program_classes_in_import_cycles() {
    differential::compare_error([
        (
            "input.py",
            indoc! {"
                import a

                try:
                    a.call_b()
                except Exception as e:
                    print('late', repr(e))
                print(repr(a.make()), isinstance(a.Sub(1), a.Err))
                raise a.Sub('end')
            "},
        ),
        (
            "a.py",
            indoc! {"
                class AppError(Exception):
                    pass


                def call_b() -> None:
                    import b

                    b.raise_it()


                def first() -> None:
                    try:
                        call_b()
                    except AttributeError:
                        print('early')


                first()
                Err = AppError


                class Sub(Err):
                    pass


                def make() -> Exception:
                    return Err('made')
            "},
        ),
        (
            "b.py",
            indoc! {"
                def raise_it() -> None:
                    import a

                    raise a.Err('x')
            "},
        ),
    ]);
}

#[test]
fn rejects_aliases_that_are_not_program_classes() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import TypeAlias


        class AppError(Exception):
            pass


        type TA = AppError
        Str: TypeAlias = 'AppError'
        E2 = TA
        E3 = Str
        Maybe = AppError | None


        def r1() -> None:
            raise TA('a')


        def r2() -> None:
            raise Str('a')


        def r3() -> None:
            raise E2('a')


        def r4() -> None:
            raise E3('a')


        def r5() -> None:
            print(isinstance(3, Maybe))
    "}), @"
    input.py:16:11: error[unsupported-syntax] a type alias used as a value is not supported
    input.py:16:11: error[not-callable] Object of type `TypeAliasType` is not callable
    input.py:20:11: error[unsupported-syntax] a type alias used as a value is not supported
    input.py:20:11: error[not-callable] Object of type `str` is not callable
    input.py:24:11: error[unsupported-syntax] a type alias used as a value is not supported
    input.py:24:11: error[not-callable] Object of type `TypeAliasType` is not callable
    input.py:28:11: error[unsupported-syntax] a type alias used as a value is not supported
    input.py:28:11: error[not-callable] Object of type `str` is not callable
    input.py:32:25: error[unsupported-syntax] a type alias used as a value is not supported
    ");
}

#[test]
fn functions_read_a_class_that_a_variable_is_rebound_to() {
    differential::compare(indoc! {"
        class A(Exception):
            pass


        class B(Exception):
            pass


        Err = A


        def between() -> None:
            raise Err('between')


        def caught() -> None:
            try:
                between()
            except Err as error:
                print(type(error), repr(error))


        caught()


        Err = B


        def after() -> None:
            raise Err('after')


        caught()
        try:
            after()
        except A:
            print('A')
        except B:
            print('B')


        print(Err, [Err])
    "});
}

#[test]
fn aliases_of_classes_are_values() {
    differential::compare([
        (
            "input.py",
            indoc! {"
                import lib


                class Point:
                    pass


                def make(cls: type[Point]) -> Point:
                    return cls()


                P = Point
                print(P, [P], P == Point)
                make(P)
                print(lib.Err)
            "},
        ),
        (
            "lib.py",
            "class AppError(Exception): pass\nErr = AppError\n",
        ),
    ]);
}

// A name that a function binds with `global` can hold another value.
#[test]
fn a_deleted_name_of_a_class_is_a_variable() {
    differential::compare(indoc! {r#"
        class A:
            def __repr__(self) -> str:
                return "A()"


        k = A


        def make() -> object:
            return k()


        print(k(), make())
        del k
        try:
            make()
        except NameError:
            print("unbound")
    "#});
}

#[test]
fn rejects_class_aliases_that_a_function_replaces() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class AppError(Exception):
            pass


        Err = AppError


        def change() -> None:
            global Err
            Err = 3


        def fail() -> None:
            raise Err('x')
    "}), @"input.py:14:11: error[not-callable] Object of type `Literal[3]` is not callable");
}

#[test]
fn values_tested_against_a_class_alias_stay_usable() {
    differential::compare(indoc! {"
        class A:
            n = 1


        class B(A):
            m = 2

            def __eq__(self, other: object) -> bool:
                if isinstance(other, Y):
                    return self.m == other.m
                return other == 1


        Y = B


        def f(v: A | int) -> int:
            if isinstance(v, Y):
                return v.m
            if isinstance(v, A):
                return v.n
            return v


        print(f(A()), f(B()), f(3), B() == B(), B() == 1)
    "});
}

#[test]
fn rejects_classes_that_a_module_binds_in_a_block() {
    insta::assert_snapshot!(differential::rejected([
        ("input.py", "import lib\nfrom lib import C, Err\nif isinstance(1, lib.Err):\n    raise lib.Err('a')\ntry:\n    raise Err('b')\nexcept Err:\n    raise C('c')\n"),
        ("lib.py", "import other\nif other.flag():\n    from other import C, Err\n"),
        ("other.py", "class C(Exception): pass\nErr = C\ndef flag() -> bool:\n    return False\n"),
    ]), @"
    input.py:2:17: error[unsupported-operation] importing `C`, which `lib` binds in a block is not supported
    input.py:3:18: error[unsupported-operation] reading `Err`, which `lib` binds in a block is not supported
    ");
}

#[test]
fn rejects_type_variables_that_run_code() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import Annotated, TypeVar


        def one() -> int:
            return 1


        A = TypeVar("A", bound=Annotated[int, 1 // 0])
        B = TypeVar("B", int, Annotated[str, one()])
        C = TypeVar("C", bound="list[int]", covariant=True)
        D = TypeVar("D", bound=list[int] | None)
        E = TypeVar("E", int, str)


        def f(a: A, b: B, d: D, e: E) -> None:
            pass
    "#}), @"
    input.py:8:24: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:9:23: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    ");
}

// Before 3.14 a `def` hashes the metadata of its annotations.
const ANNOTATED_PARAMETERS: &str = indoc! {r#"
    from typing import Annotated


    class Marker:
        def __init__(self, n: int) -> None:
            self.n = n


    class Hashed(Marker):
        def __hash__(self) -> int:
            raise ValueError("hash")


    hashed = Hashed(1)
    plain = [1]


    def accepted(a: Annotated[int, 1, "a", plain], b: list[Annotated[int, len]]) -> int:
        local: Annotated[int, hashed] = a
        return local


    def parameter(x: Annotated[int, hashed]) -> int:
        return x


    def call(x: Annotated[int, Hashed(2)]) -> int:
        return x


    def result() -> Annotated[int, (1, hashed)] | None:
        return None


    class C:
        x: Annotated[int, hashed]

        def __init__(self) -> None:
            self.x: Annotated[int, hashed] = 1


    y: Annotated[int, hashed] = 1
    print(accepted(1, []), parameter(1), call(1), result(), C().x, y)
"#};

#[test]
fn rejects_annotations_whose_metadata_is_not_a_literal() {
    insta::assert_snapshot!(support::errors(&support::rejection(
        ANNOTATED_PARAMETERS,
        &["--output-format", "concise", "--python-version", "3.11"],
    )), @"
    input.py:18:17: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:18:51: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:23:18: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:27:13: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:31:17: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:36:8: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:42:4: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    ");
}

#[test]
fn annotations_that_python_does_not_evaluate_take_any_metadata() {
    let postponed = format!("from __future__ import annotations\n{ANNOTATED_PARAMETERS}");
    differential::compare(postponed.as_str());
    differential::compare_since("3.14", ANNOTATED_PARAMETERS);
}

#[test]
fn blocks_functions_and_classes_bind_classes() {
    differential::compare(indoc! {"
        class AppError(Exception):
            pass


        class Other(Exception):
            pass


        Dup = AppError
        Dup = Other
        if len('ab') > 1:
            Blk = AppError


        def raise_dup() -> None:
            raise Dup('a')


        def raise_block() -> None:
            raise Blk('b')


        def raise_local() -> None:
            Loc = AppError
            raise Loc(1)


        class Holder:
            Cls = AppError
            Also = Cls


        print(Dup, [Dup], Holder.Also is AppError, Holder.Cls('c').args)
        for run in (raise_dup, raise_block, raise_local):
            try:
                run()
            except Dup as error:
                print('dup', error)
            except Holder.Also as error:
                print('app', error)
    "});
}

const ANNOTATIONS_THAT_CALL: &str = indoc! {r#"
    from typing import Annotated


    def mark(n: int) -> int:
        print("ran", n)
        return n


    def f(x: Annotated[int, mark(1)]) -> list[Annotated[int, -mark(2)]]:
        y: Annotated[int, mark(3)] = x
        return [y]


    class C:
        x: Annotated[int, mark(4)] = 1


    z: Annotated[int, mark(5)] = 1


    class Marker:
        def __init__(self, n: int) -> None:
            self.n = mark(n)


    a: Annotated[int, Marker(6)] = 1
    print(f(1), C().x, z, a)
"#};

#[test]
fn rejects_annotations_that_run_code() {
    insta::assert_snapshot!(support::errors(&support::rejection(
        ANNOTATIONS_THAT_CALL,
        &["--output-format", "concise", "--python-version", "3.13"],
    )), @"
    input.py:9:10: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:9:38: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:15:8: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:18:4: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    input.py:26:4: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    ");
}

#[test]
fn annotations_that_python_does_not_evaluate_run_nothing() {
    differential::compare_since("3.14", ANNOTATIONS_THAT_CALL);
}

#[test]
fn annotations_read_names_when_python_evaluates_them() {
    differential::compare(indoc! {r#"
        def value() -> int:
            print("default")
            return 1


        def make() -> None:
            def f(x: "int" = value(), *, y: A | None = None) -> None:
                print(x)

            f()


        def result() -> None:
            def f() -> list[A]:
                return []

            print(f())


        for function in [make, result]:
            try:
                function()
            except NameError as error:
                print("NameError")


        class A:
            list: int = 1


        make()
        result()
        print(A().list)
    "#});
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                from typing import TYPE_CHECKING, TypeVar

                if TYPE_CHECKING:
                    from lib import Number

                T = TypeVar('T', bound=Number)
                print('not reached')
            "},
        ),
        ("lib.py", "class Number:\n    pass\n"),
    ]), @"input.py:6:24: error[possibly-unbound] reading `Number` before every path assigns it is not supported");
    insta::assert_snapshot!(support::errors(&support::rejection(
        indoc! {r#"
            from typing import Annotated

            type Args = tuple[int, str]


            def f(*args: *Args) -> None:
                print(args)


            def g(*args: *"tuple[int, str]") -> None:
                print(args)


            def h(x: tuple[*Annotated[tuple[int], 1]]) -> None:
                print(x)
        "#},
        &["--output-format", "concise", "--python-version", "3.13"],
    )), @"
    input.py:6:14: error[unsupported-syntax] an annotation that runs code is not supported
    input.py:10:14: error[unsupported-syntax] an annotation that runs code is not supported
    input.py:14:10: error[unsupported-syntax] an annotation that runs code is not supported
    ");
    differential::compare(indoc! {"
        def f(*args: *tuple[int, str]) -> None:
            print(args)


        f(1, 'ok')
    "});
    // The body has not bound the name yet, which later releases do not mind.
    differential::compare_before(
        "3.14",
        indoc! {r#"
            class Pair:
                def items(self) -> list[int]:
                    return [1, 2]

                def list(self) -> str:
                    return "list"


            print(Pair().items(), Pair().list())
        "#},
    );
}
