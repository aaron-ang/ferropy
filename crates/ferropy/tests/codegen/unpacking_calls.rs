//! Calls that unpack arguments, functions that collect them, and dict
//! displays that unpack mappings.

use indoc::{formatdoc, indoc};

use crate::differential;

#[test]
fn functions_collect_arguments() {
    differential::compare(indoc! {"
        def show(first: int, *rest: int, sep: str = ',', **named: str) -> None:
            print(first, rest, sep, named, len(rest), [*named])
            for item in rest:
                print(item + 1)
            for name, value in named.items():
                print(name + value)

        def side(name: str, value: int) -> int:
            print(name)
            return value

        def text(name: str) -> str:
            print(name)
            return name * 2

        def total(*args: float) -> float:
            result = 0.0
            for arg in args:
                result += arg
            return result

        def last(*args: str) -> str | None:
            return args[-1] if args else None

        def positional(a: int, /, **named: int) -> None:
            print(a, named)

        def both(*args: list[int], **named: int | None) -> None:
            args[0].append(9)
            named['new'] = None
            print(args, named)

        show(1)
        show(1, 2, 3)
        show(1, sep=';', b='x', a='y')
        show(side('a', 1), side('b', 2), side('c', 3), z=text('z'), sep=text('s'), y=text('y'))
        show(True, False, 5)
        show(first=4, other='o')
        print(total(), total(1, 2.5, True), last(), last('a', 'b'))
        positional(1, a=2)
        numbers = [1]
        both(numbers, [2], n=1)
        print(numbers)
    "});
}

#[test]
fn calls_unpack_iterables_and_mappings() {
    differential::compare(indoc! {"
        def show(a: int, b: int, c: int = 30, *rest: int, d: int = 40, **named: int) -> int:
            print(a, b, c, rest, d, named)
            return a

        def side(name: str) -> list[int]:
            print(name)
            return [len(name)]

        def fixed(a: int, b: str, c: float | None = None) -> None:
            print(a, b, c)

        def join(*parts: str, end: str = '.') -> str:
            result = ''
            for part in parts:
                result += part
            return result + end

        def forward(*args: int, **named: int) -> int:
            return show(*args, **named)

        numbers = [1, 2]
        show(*numbers)
        show(*numbers, 3, *numbers, 4)
        show(0, *numbers, 3, d=4, e=5)
        show(*numbers, **{'x': 4}, y=5)
        show(1, **{'b': 2}, d=6)
        show(1, 2, 3, 4, *numbers)
        show(*side('aa'), *side('b'), **{'z': 1}, d=side('ddd')[0])
        show(d=side('late')[0], *side('early'), *side('b'))
        show(*(1, 2), *{3}, *{4: 'x'})
        fixed(*(1, 'x'))
        fixed(*(1, 'x', 2.5))
        fixed(1, *('y',), c=3)
        print(join(*'abc'), join(*['x', 'y'], end='!'), join('a', *{'k': 1}))
        print(forward(1, 2, 3, 4, e=5), forward(*numbers, d=1))
        numbers2 = numbers
        def grow(first: int, *rest: int) -> None:
            numbers2.append(first)
            print(rest)
        grow(*numbers)
        grow(*numbers)
        print(numbers)
    "});
}

#[test]
fn calls_unpack_objects_with_keys() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        class Settings:
            def __init__(self, names: list[str]) -> None:
                self.names = names

            def keys(self) -> list[str]:
                print('keys')
                return self.names

            def __getitem__(self, name: str) -> int:
                print('get', name)
                return len(name)


        class Loud(Settings):
            def __getitem__(self, name: str) -> int:
                return 100


        class Numbers:
            def keys(self) -> list[int]:
                return [1, 2]

            def __getitem__(self, key: int) -> int:
                print('get', key)
                return key


        class Empty:
            pass


        class Point:
            def __init__(self, a: int, bb: int = 0) -> None:
                print('point', a, bb)

            def move(self, a: int, **rest: int) -> int:
                print('move', a, rest)
                return a


        class Child(Point):
            def move(self, a: int, **rest: int) -> int:
                print('child', a, rest)
                return a


        def keep(f: Callable[..., int]) -> Callable[..., int]:
            return f


        def show(a: int, bb: int = 5, *, ccc: int = 6, **rest: int) -> int:
            print(a, bb, ccc, rest)
            return a


        @keep
        def stored(**rest: int) -> int:
            print(rest)
            return len(rest)


        def later(name: str) -> int:
            print('later', name)
            return 1


        def move(point: Point, settings: Settings) -> None:
            if 'a' in settings.names:
                point.move(**settings)
            else:
                point.move(1, **settings, z=later('z'))


        some = Settings(['a', 'bb', 'dddd'])
        show(**some)
        show(**Settings(['a']), ccc=later('ccc'))
        show(1, **Settings(['bb']), **Loud(['ccc', 'x']))
        stored(**some, y=2)
        Point(**Settings(['a', 'bb']))
        move(Child(1), some)
        move(Point(1), Settings(['q']))
        Empty(**Settings([]))
        for run in range(6):
            try:
                if run == 0:
                    show(1, **Settings(['a']))
                elif run == 1:
                    show(**Settings(['a']), **Settings(['a', 'z']))
                elif run == 2:
                    show(**Numbers())  # ty: ignore
                elif run == 3:
                    stored(**Numbers())  # ty: ignore
                elif run == 4:
                    Point(**Settings(['zz']))
                else:
                    Empty(**Settings(['zz']))
            except TypeError:
                print('type error', run)
    "});
}

#[test]
fn calls_unpack_a_mapping_of_several_classes() {
    differential::compare(indoc! {"
        class Names:
            def keys(self) -> list[str]:
                return ['a']

            def __getitem__(self, name: str) -> int:
                print('names', name)
                return 1


        class Pair:
            def keys(self) -> tuple[str, str]:
                return ('b', 'a')

            def __getitem__(self, name: str) -> int:
                print('pair', name)
                return 2


        class Numbers:
            def keys(self) -> list[int]:
                return [1]

            def __getitem__(self, key: int) -> int:
                return key


        class Point:
            def __init__(self, a: int, b: int = 0) -> None:
                print('point', a, b)


        def show(a: int, **rest: int) -> int:
            print(a, rest)
            return a


        def call(mapping: Names | Pair) -> None:
            show(**mapping)
            show(**mapping, c=3)
            Point(**mapping)
            print(dict(**mapping))


        def fail(mapping: Names | Numbers) -> None:
            try:
                show(**mapping)  # ty: ignore
            except TypeError:
                print('type error')


        call(Names())
        call(Pair())
        fail(Names())
        fail(Numbers())
        one: Names | Pair = Pair()
        show(**one)
    "});
}

#[test]
fn rejects_unpacking_other_values_as_a_mapping() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Pairs:
            def __iter__(self) -> 'Pairs':
                return self

            def __next__(self) -> tuple[str, int]:
                raise StopIteration

        class Base:
            pass

        class Table(Base):
            def keys(self) -> list[str]:
                return ['a']

            def __getitem__(self, key: str) -> int:
                return 1

        def show(a: int) -> None:
            print(a)

        def pick(base: Base, value: object) -> None:
            show(**base)  # ty: ignore
            show(**value)  # ty: ignore

        show(**Pairs())  # ty: ignore
    "}), @"
    input.py:22:12: error[unsupported-syntax] reading entries from an object whose class or subclass sets `keys` in another way is not supported
    input.py:23:12: error[unsupported-syntax] reading entries from a value that can be an object with `keys` is not supported
    input.py:25:8: error[unsupported-operation] `**` of a value that is not a dict or an object with `keys` is not supported
    ");
}

#[test]
fn keywords_run_before_a_sole_starred_argument_expands() {
    differential::compare(indoc! {"
        from collections.abc import Callable

        def keep(f: Callable[..., int]) -> Callable[..., int]:
            return f

        def change(items: list[int]) -> int:
            print('change')
            items.append(2)
            return 0

        def mapping(items: list[int]) -> dict[str, int]:
            return {'y': change(items)}

        def direct(*args: int, y: int) -> int:
            print(args, y)
            return 0

        @keep
        def stored(*args: int, y: int) -> int:
            print(args, y)
            return 0

        class Base:
            def __init__(self, *args: int, y: int) -> None:
                print('init', args, y)

            def method(self, *args: int, y: int) -> None:
                print('base', args, y)

        class Child(Base):
            def method(self, *args: int, y: int) -> None:
                print('child', args, y)

        def dispatch(base: Base) -> None:
            items = [1]
            base.method(*items, y=change(items))
            base.method(0, *items, y=change(items))
            base.method(*items, **mapping(items))

        a = [1]
        direct(*a, y=change(a))
        direct(0, *a, y=change(a))
        direct(*a, *a, y=change(a))
        direct(*a, **mapping(a))
        b = [1]
        stored(*b, y=change(b))
        stored(0, *b, y=change(b))
        stored(*b, *b, y=change(b))
        stored(*b, **mapping(b))
        c = [1]
        Base(*c, y=change(c))
        dispatch(Child(y=0))
        dispatch(Base(y=0))
    "});
}

#[test]
fn keywords_run_before_their_names_merge() {
    differential::compare(indoc! {"
        from collections.abc import Callable

        def keep(f: Callable[..., int]) -> Callable[..., int]:
            return f

        def trace(name: str) -> int:
            print(name)
            return 1

        def direct(**named: int) -> int:
            print(named)
            return 0

        @keep
        def stored(**named: int) -> int:
            print(named)
            return 0

        given = {'x': 1}
        try:
            direct(**given, x=trace('x'), y=trace('y'))
        except TypeError:
            print('TypeError')
        try:
            stored(**given, x=trace('x'), y=trace('y'))
        except TypeError:
            print('TypeError')
        try:
            stored(x=trace('x'), **given, y=trace('y'))
        except TypeError:
            print('TypeError')
        stored(a=trace('a'), **given, y=trace('y'), z=trace('z'))
    "});
}

#[test]
fn functions_with_collected_arguments_nest_and_pass_as_values() {
    differential::compare([
        (
            "input.py",
            indoc! {"
                from collections.abc import Callable

                from other import collect

                def outer(*items: int, **named: int) -> int:
                    def total(*more: int) -> int:
                        result = 0
                        for item in [*items, *more]:
                            result += item
                        return result + len(named)

                    def reset() -> None:
                        nonlocal items
                        items = (100,)

                    print(total(), total(1, 2), total(*items))
                    reset()
                    return total(1)

                def apply(f: Callable[[int, int], int]) -> int:
                    return f(3, 4)

                print(outer(1, 2, a=1), outer())
                print(apply(collect), apply(outer))
                print(sorted([3, 1, 2], key=collect), collect(5, 6, x=7), collect(*(8, 9), **{'x': 1}))
            "},
        ),
        (
            "other.py",
            indoc! {"
                def collect(first: int, *rest: int, **named: int) -> int:
                    print(first, rest, named)
                    return -first
            "},
        ),
    ]);
}

#[test]
fn unpacked_arguments_that_do_not_fit() {
    for call in [
        "f(*items(1))",
        "f(*items(4))",
        "f(*items(2), **entries('b'))",
        "f(1, **entries('bx'))",
        "f(1, **entries('ab'))",
        "f(1, 2, **entries('d'), d=side(4))",
        "f(side(1), *items(0), **entries('d'))",
        "g(1, **entries('n'), n=side(3))",
        "g(**entries('n'))",
        "g(1, **entries('ab'), b=side(3))",
    ] {
        differential::compare_error(&formatdoc! {"
            def f(a: int, b: int, c: int = 3, *, d: int = 4) -> None:
                print(a, b, c, d)

            def g(a: int, *rest: int, **named: int) -> None:
                print(a, rest, named)

            def side(n: int) -> int:
                print('side', n)
                return n

            def items(n: int) -> list[int]:
                return [i for i in range(n)]

            def entries(names: str) -> dict[str, int]:
                return {{name: 1 for name in names}}

            print('start')
            {call}
        "});
    }
}

#[test]
fn dict_displays_unpack_mappings() {
    differential::compare(indoc! {"
        def side(name: str) -> dict[str, int]:
            print(name)
            return {name: len(name)}

        def key(name: str) -> str:
            print('key', name)
            return name

        base = {'a': 1, 'b': 2}
        print({**base}, {**base, 'a': 3}, {'b': 0, 'c': 1, **base, 'd': 4})
        print({**base, **{'b': 9, 'e': 5}, 'a': 7, **{}})
        print({key('x'): 1, **side('yy'), key('z'): 2, **side('x')})
        copy = {**base}
        copy['a'] = 100
        print(base, copy)
        mixed: dict[str, int | str] = {**base, 'name': 'n'}
        print(mixed, len({**mixed, **base}))
    "});
    differential::compare_error(indoc! {"
        def side() -> dict[str, int]:
            print('side')
            return {}

        print({(1, [2]): 1, **side()})
    "});
}

#[test]
fn rejects_dynamic_and_unknown_collections() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable
        from typing import Any

        def plain(*args, **named) -> None:
            print(args)

        def dynamic(*args: Any, **named: list[Any]) -> None:
            print(args, named)

        def functions(*args: Callable[[int], int]) -> None:
            print(args[0](1))

        def call(f: Callable[[int], int], values: tuple[int]) -> None:
            print(f(*values))

        print(max(*[1, 2]))
        print({**[(1, 2)]})
        call(abs, (1,))
        plain(1)
        dynamic(1)
        functions(abs)
    "}), @"
    input.py:4:12: error[missing-annotation] unannotated parameter `*args`
    input.py:4:20: error[missing-annotation] unannotated parameter `**named`
    input.py:7:20: error[dynamic-type] `Any` has type tuple[Any, ...]
    input.py:16:11: error[unsupported-syntax] starred argument is not supported yet
    input.py:17:10: error[invalid-argument-type] Argument expression after ** must be a mapping type: Found `list[tuple[int, int]]`
    ");
}

#[test]
fn unpacked_calls_around_try() {
    differential::compare(indoc! {r#"
        def ratio(top: int, bottom: int = 1, *rest: int, scale: int = 1) -> float:
            print("ratio", top, bottom, rest, scale)
            return top / bottom * scale


        def attempt(numbers: list[int], options: dict[str, int]) -> float:
            result = -1.0
            try:
                result = ratio(*numbers, **options)
            except ZeroDivisionError:
                result = ratio(*[*numbers, 1][2:], scale=2)
            except TypeError:
                return -2.0
            finally:
                print("finally", {**options, "result": 0})
            return result


        print(attempt([4, 2], {}), attempt([0, 5, 9], {"scale": 3}))
        print(attempt([3, 0], {"scale": 3}), attempt([], {}), attempt([1], {"other": 3}))


        def collect(*xs: int, **named: int) -> list[int]:
            out: list[int] = []
            for x in xs:
                try:
                    out.append(named["a"] // x)
                except (KeyError, ZeroDivisionError):
                    break
                finally:
                    out.append(len(named))
            else:
                out.append(0)
            return out


        print(collect(1, 2, a=6), collect(1, 0, 2, a=6), collect(1), collect())
    "#});
}
