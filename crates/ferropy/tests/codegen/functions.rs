use indoc::{formatdoc, indoc};

use crate::differential::{self, assert_translation};

#[test]
fn keyword_arguments() {
    differential::compare(indoc! {"
        def area(width: int, height: int = 2, *, scale: int = 1) -> int:
            return width * height * scale


        def label(text: str, /, suffix: str = '!') -> str:
            return text + suffix


        def trace(tag: str, value: int) -> int:
            print('argument', tag)
            return value


        print(area(3), area(3, 4), area(width=5), area(height=6, width=2))
        print(area(2, scale=3), area(scale=2, height=3, width=4))
        print(label('hi'), label('hi', suffix='?'), label('a', '.'))
        print(area(height=trace('height', 2), width=trace('width', 3)))
        print(area(trace('width', 1), scale=trace('scale', 2), height=trace('height', 3)))
    "});
}

#[test]
fn keyword_arguments_widen_parameters() {
    differential::compare(indoc! {"
        def total(a: int, *, b: int = 0) -> int:
            return a + b


        print(total(1, b=True), total(b=2, a=False), total(True))
    "});
}

#[test]
fn keyword_unpacking() {
    differential::compare(indoc! {"
        def area(width: int, height: int = 2, *, scale: int = 1) -> int:
            return width * height * scale


        def label(text: str, /, suffix: str = '!', *, tail: str = '') -> str:
            return text + suffix + tail


        def total(xs: list[int], start: int | None = None) -> int:
            acc = 0 if start is None else start
            for x in xs:
                acc += x
            return acc


        def trace(tag: str, value: int) -> int:
            print('argument', tag)
            return value


        def grow(xs: dict[str, int]) -> int:
            xs['scale'] = 100
            return 1


        sizes = {'height': 3, 'width': 4}
        print(area(**sizes), area(**sizes, scale=2), area(5, **{'scale': 3}))
        print(area(**{'width': 1}, **{'scale': 7}), area(scale=2, **{'width': 3}))
        print(label('hi', **{'suffix': '?'}), label('hi', **{'tail': '.'}))
        lists = {'xs': [1, 2, 3]}
        print(total(**lists, start=10), lists)
        print(area(trace('width', 2), **{'scale': trace('scale', 3)}, height=trace('height', 4)))
        merged = {'width': 2}
        print(area(**merged, height=grow(merged)), merged)
        words: dict[str, str] = {}
        print(label('x', **words), label('y', suffix='.', **words))
        words['tail'] = '+'
        print(label('x', **words), label('y', suffix='.', **words))
    "});
}

#[test]
fn keyword_unpacking_with_function_arguments() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        def apply(x: int, f: Callable[[int], int]) -> int:
            return f(x)


        def double(v: int) -> int:
            return v * 2


        numbers: dict[str, int] = {'x': -3}
        print(apply(f=double, **numbers), apply(**numbers, f=lambda v: v + 1))
    "});
}

#[test]
fn keyword_unpacking_in_nested_functions() {
    differential::compare(indoc! {"
        def outer(k: int) -> int:
            def add(a: int, b: int = 0) -> int:
                return a + b + k

            return add(**{'a': 1}) + add(**{'b': 2, 'a': 3})


        print(outer(10))
    "});
}

#[test]
fn keyword_unpacking_errors() {
    let program = |call: &str, extra: &str| {
        formatdoc! {"
            def f(a: int, b: int, c: int, d: int = 0, *, k: int = 0, kw: int) -> int:
                return a


            def p(a: int, b: int, /, c: int = 0) -> int:
                return a


            def outer(extra: dict[str, int]) -> int:
                def h(a: int, b: int = 0) -> int:
                    return a

                return h(**extra, a=2)


            def trace(tag: str) -> int:
                print('argument', tag)
                return 1


            one: dict[str, int] = {{'a': 1}}
            two: dict[str, int] = {{'a': 2}}
            extra: dict[str, int] = {{{extra}}}
            print('start')
            print({call})
        "}
    };
    for (call, extra) in [
        ("f(**extra)", "'aa': 1"),
        ("f(1, 2, 3, kw=4, **extra)", "'K': 5"),
        ("f(1, 2, 3, kw=4, **extra)", "'zzz': 5"),
        ("p(1, 2, **extra)", "'x': 1, 'b': 2"),
        ("p(1, 2, **extra)", "'b': 1, 'a': 2"),
        ("f(1, **one)", ""),
        ("f(**one, a=trace('a'))", ""),
        ("f(a=trace('a'), **one)", ""),
        ("f(**extra, c=trace('c'), **two, b=trace('b'))", "'b': 1"),
        ("f(**one, **two)", ""),
        ("outer(one)", ""),
        ("f(**extra)", "'d': 1, 'b': 2"),
        ("f(**extra)", "'a': 1, 'b': 2, 'c': 3"),
        ("f(1, **extra)", "'b': 2, 'c': 3, 'x': 4"),
    ] {
        differential::compare_messages(program(call, extra).as_str());
    }
    differential::compare_messages([
        (
            "main.py",
            indoc! {"
                import lib

                one: dict[str, int] = {'a': 1}
                print(lib.f(**one, **one))
            "},
        ),
        (
            "lib.py",
            indoc! {"
                def f(a: int) -> int:
                    return a
            "},
        ),
    ]);
}

#[test]
fn rejects_keyword_unpacking_without_proven_values() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Any


        def f(a: int = 0, flag: bool = False) -> int:
            return a


        def g(a: int) -> int:
            return a


        anything: dict[str, Any] = {'a': 1}
        print(f(**anything))
        flags: dict[str, bool] = {'flag': True}
        print(f(**flags))
        keys: dict[Any, int] = {'a': 1}
        print(g(**keys))
        maybe: dict[str, int | None] = {'a': 1}
        print(g(**maybe))
    "}), @"
    input.py:13:11: error[unsupported-operation] reading a mutable container item with dynamic Python type is not supported
    input.py:15:7: error[unsupported-operation] implicitly converting a value with an unproven runtime kind to `bool` is not supported
    input.py:17:11: error[unsupported-operation] `**` unpacking a mapping whose keys are not proven to be `str` is not supported
    input.py:19:7: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    ");
}

#[test]
fn print_separator_and_end() {
    differential::compare(indoc! {"
        def pick(flag: bool) -> str | None:
            if flag:
                return '+'
            return None


        def grow() -> str:
            xs.append(2)
            return ' | '


        print(1, 2, 3, sep=', ')
        print('a', 'b', sep='')
        print('no newline', end='')
        print(' continued')
        print(1, 2, sep=None, end=None)
        print('x', 'y', sep='{}', end=' }\\n')
        s = '-'
        e = '!\\n'
        print(1, 2, 3, sep=s, end=e)
        print(1, 2, sep=pick(True), end=pick(False))
        print(end='')
        print(sep=pick(True))
        print('one', sep=pick(False))
        xs = [1]
        print(xs, len(xs), sep=grow())
        print('tail', end='')
    "});
}

#[test]
fn starred_print_separator_and_end() {
    differential::compare(indoc! {"
        def trace(tag: str, text: str) -> str:
            print('argument', tag)
            return text


        def grow() -> str:
            xs.append(3)
            return ' | '


        def widen() -> str:
            d[2] = 0
            return '-'


        xs = [1, 2.5, None]
        print(*xs, sep=', ')
        print(*xs, 'tail', sep='', end='!\\n')
        print(*[], sep='-', end='.\\n')
        print(0, *'ab', sep=trace('sep', '/'), end=trace('end', '\\n'))
        print(*xs, sep=grow())
        print(0, *xs, sep=grow())
        print(*xs, *xs, end=grow() + '\\n')
        d = {1: 0}
        print(*d, sep=widen())
        words: list[str] = []
        print(*words, sep=trace('sep', '+'))
    "});
}

#[test]
fn print_flush() {
    differential::compare(indoc! {"
        def mark(tag: str, flush: bool) -> bool:
            print('mark', tag)
            return flush


        def count(xs: list[int]) -> int:
            print('progress', end='... ', flush=True)
            return len(xs)


        print('a', flush=True)
        print('b', end='', flush=False)
        print(' c')
        print('d', sep=', ', flush=mark('flush', True), end='!\\n')
        print('e', 'f', flush=mark('skip', False), sep=', ')
        print(count([1, 2]))
        x = print(end='', flush=True)
        print(x)
        xs = [1, 2]
        print(*xs, sep='-', end='.\\n', flush=mark('lone', True))
        y = print(0, *xs, sep=', ', end='\\n', flush=True)
        print(y, print(*xs, sep='+', end='=\\n', flush=mark('value', False)))
    "});
}

#[test]
fn print_flush_calls() {
    assert_translation!(indoc! {"
        def show(flush: bool) -> None:
            print('always', flush=True)
            print('never', flush=False)
            print('maybe', flush=flush)


        show(True)
    "});
}

#[test]
fn constant_print_separators_are_folded() {
    assert_translation!("print(1, 'b', sep=', ', end='!\\n')\n");
}

#[test]
fn print_values() {
    differential::compare(indoc! {"
        def show(value: None) -> str:
            return 'got ' + str(value)


        def mark(tag: str) -> str:
            print('mark', tag)
            return tag


        def run(sep: str) -> None:
            result = print('a', 'b', sep=sep)
            print(result, show(print('c', end=sep)))


        x = print('a', 'b', sep='-')
        print(x)
        print(print('inner', end='!'))
        print(show(print(1, 2, end=' ')), print(sep=mark('sep')), mark('after'))
        xs = [print('in list')]
        print(xs)
        run(', ')
        ys = [1, 2]
        z = print(*ys, sep=mark('sep'), end='.\\n')
        print(z, print(*ys, 0, sep='+'))
    "});
}

#[test]
fn print_keywords_in_a_function() {
    differential::compare(indoc! {"
        def trace(tag: str, text: str) -> str:
            print('argument', tag)
            return text


        def show(a: int, b: int, sep: str) -> None:
            print(a, b, end=trace('end', '.\\n'), sep=trace('sep', sep))
            print(a, b, sep=sep)


        show(1, 2, '+')
    "});
}

#[test]
fn print_end_before_an_error() {
    differential::compare_error(
        indoc! {"
            def fail(n: int) -> int:
                return 1 // n


            print('partial', end='')
            print(fail(0))
        "},
        "ZeroDivisionError",
    );
}

#[test]
fn computed_defaults() {
    differential::compare(indoc! {"
        def trace(tag: str, value: int) -> int:
            print('default', tag)
            return value


        N = 4


        def scaled(x: int = N * 2, *, y: int = trace('y', 3)) -> int:
            return x + y


        print('before')


        def offset(a: int = trace('a', 1), b: int = 0, *, c: int = trace('c', 2)) -> int:
            return a + b + c


        print('after')
        N = 100
        print(offset(), offset(10), offset(c=20), offset(b=5))
        print(scaled(), scaled(y=1))


        def pair(p: tuple[int, int] = (1, 2), q: float = 0.5 * 3) -> tuple[int, int]:
            print(q)
            return p


        print(pair(), pair((3, 4), 1))
    "});
}

#[test]
fn defaults_known_to_be_set_are_read_unchecked() {
    assert_translation!(indoc! {"
        n = 3


        def scaled(x: int = 2, y: int = n + 1) -> int:
            return x * y


        print(scaled())
    "});
}

#[test]
fn computed_defaults_widen_parameters() {
    differential::compare(indoc! {"
        def flag() -> bool:
            return True


        n = 3


        def scale(x: int = flag(), q: float = n) -> float:
            return x * q


        print(scale(), scale(2), scale(q=1.5))
    "});
}

#[test]
fn default_raises_when_the_def_runs() {
    differential::compare_error(
        indoc! {"
            def divide(n: int) -> int:
                return 1 // n


            print('before')


            def f(x: int = divide(0)) -> int:
                return x


            print(f())
        "},
        "ZeroDivisionError",
    );
}

#[test]
fn mutable_defaults_are_shared() {
    differential::compare(indoc! {"
        def first() -> list[int]:
            return later()


        def later(xs: list[int] = []) -> list[int]:
            xs.append(len(xs))
            return xs


        def append(item: int, items: list[int] = []) -> list[int]:
            items.append(item)
            return items


        def tally(word: str, counts: dict[str, int] = {}) -> int:
            counts[word] = counts.get(word, 0) + 1
            return counts[word]


        def optional(xs: list[int] | None = [5]) -> int:
            if xs is None:
                return 0
            xs.append(1)
            return len(xs)


        print(first(), first())
        print(append(1), append(2), append(3, [0]))
        print(tally('a'), tally('b'), tally('a'), tally('a', {}))
        print(optional(), optional(), optional(None))
    "});
}

#[test]
fn defaults_across_modules() {
    differential::compare([
        (
            "main.py",
            indoc! {"
                import shapes
                from shapes import grow

                print(shapes.grow(), grow(), shapes.grow(step=10))
                print(shapes.area(2), shapes.area(width=3, height=4), shapes.SIZES)
                print(shapes.area(height=len(shapes.SIZES), width=grow()))
            "},
        ),
        (
            "shapes.py",
            indoc! {"
                def sum_of(xs: list[int]) -> int:
                    total = 0
                    for x in xs:
                        total = total + x
                    return total


                SIZES: list[int] = []


                def grow(sizes: list[int] = SIZES, *, step: int = 1) -> int:
                    sizes.append(step)
                    return sum_of(sizes)


                def area(width: int, height: int = len('ab')) -> int:
                    return width * height
            "},
        ),
    ]);
}

#[test]
fn rejects_keyword_arguments_to_other_callables() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(a: int) -> int:
            return a


        print(round(2.5, ndigits=0))
        print(1, file=None)
        print('a b'.split(sep=' '))
        print('a', **{'sep': '-'})
        x = print(1, file=None)
    "}), @"
    input.py:5:18: error[unsupported-syntax] keyword argument is not supported yet
    input.py:6:10: error[unsupported-syntax] keyword argument is not supported yet
    input.py:7:19: error[unsupported-syntax] keyword argument is not supported yet
    input.py:8:12: error[unsupported-syntax] `**` unpacking in a call is not supported
    input.py:9:14: error[unsupported-syntax] keyword argument is not supported yet
    ");
}

#[test]
fn nested_functions() {
    differential::compare(indoc! {"
        SCALE = 10


        def outer(n: int, items: list[int]) -> int:
            k = n * 2

            def add(y: int) -> int:
                return y + k

            def total(xs: list[int], start: int = 0) -> int:
                acc = start
                for x in xs:
                    acc = add(acc + x)
                return acc

            def fact(m: int) -> int:
                if m <= 1:
                    return 1
                return m * fact(m - 1)

            def push(v: int) -> None:
                items.append(v * SCALE)

            push(add(1))
            push(n)
            return total(items, start=fact(3)) + add(y=0)


        def same_names() -> int:
            def add(y: int) -> int:
                return y - 1

            return add(1)


        def add(y: int) -> int:
            return y * 100


        xs: list[int] = []
        print(outer(3, xs), xs)
        print(outer(True, [1]))
        print(same_names(), add(1))
    "});
}

#[test]
fn nested_function_defaults() {
    differential::compare(indoc! {"
        def trace(tag: str, value: int) -> int:
            print('default', tag)
            return value


        def outer(n: int) -> list[int]:
            print('outer', n)

            def collect(x: int, into: list[int] = [], *, step: int = trace('step', n)) -> list[int]:
                into.append(x * step)
                return into

            def again(x: int) -> list[int]:
                return collect(x)

            collect(1)
            again(2)
            return collect(3, step=1)


        print(outer(1))
        print(outer(2))
    "});
}

#[test]
fn nested_functions_pass_captures_through_siblings() {
    assert_translation!(indoc! {"
        def outer(x: int) -> int:
            def read() -> int:
                return x + 1

            def shadow() -> int:
                x = 100
                return read() + x

            def parameter(x: int) -> int:
                return read() * x

            return shadow() + parameter(3)


        print(outer(1))
        print(outer(5))
    "});
}

#[test]
fn nested_functions_capture_narrowed_names() {
    differential::compare(indoc! {"
        def outer(x: int | None) -> int:
            if x is None:
                return 0

            def read() -> int:
                return x + 1

            return read()


        print(outer(None))
        print(outer(4))
    "});
}

#[test]
fn nested_functions_in_modules() {
    differential::compare([
        (
            "main.py",
            indoc! {"
                import shapes

                print(shapes.area(3, 4))
            "},
        ),
        (
            "shapes.py",
            indoc! {"
                def area(width: int, height: int) -> int:
                    def scaled(factor: int) -> int:
                        return width * height * factor

                    return scaled(1) + scaled(factor=2)
            "},
        ),
    ]);
}

// A capture from a grandparent passes through the function in between, even
// where that function binds the same name itself.
#[test]
fn nested_functions_at_depth() {
    differential::compare(indoc! {"
        def outer(n: int) -> int:
            k = n * 2

            def helper() -> int:
                return k + 1

            def middle(m: int) -> int:
                j = m + 1

                def leaf(x: int) -> int:
                    return x + k + j

                def twice(x: int) -> int:
                    return leaf(x) + leaf(x + 1)

                def deepest() -> int:
                    def bottom(y: int) -> int:
                        return y * k + helper()

                    return bottom(j)

                return twice(m) + deepest()

            def shadow() -> int:
                k = 1000

                def inner() -> int:
                    return helper() + k

                return inner()

            return middle(n) + shadow()


        def again(n: int) -> int:
            def middle(m: int) -> int:
                def leaf(x: int) -> int:
                    return x - 1

                return leaf(m)

            return middle(n)


        def countdown(n: int) -> int:
            def middle(m: int) -> int:
                def leaf(x: int) -> int:
                    if x <= 0:
                        return 0
                    return middle(x - 1) + leaf(x - 1) + 1

                return leaf(m)

            return middle(n)


        print(outer(1), outer(True), again(5), countdown(4))
    "});
}

#[test]
fn nested_function_defaults_at_depth() {
    differential::compare(indoc! {"
        def trace(tag: str, value: int) -> int:
            print('default', tag)
            return value


        def outer(n: int) -> list[int]:
            def middle(m: int) -> list[int]:
                def collect(x: int, into: list[int] = [n], step: int = trace('step', m)) -> list[int]:
                    into.append(x * step)
                    return into

                def again(x: int) -> list[int]:
                    return collect(x)

                collect(1)
                again(2)
                return collect(3, step=1)

            print(middle(n + 1))
            return middle(n + 2)


        print(outer(1))
    "});
}

#[test]
fn calls_after_a_definition_in_their_block_are_unchecked() {
    assert_translation!(indoc! {"
        n = 1
        if n > 0:
            def first(x: int) -> int:
                return x + 1

            print(first(1))


        def later() -> int:
            return first(2)


        print(later())
    "});
}

// A def in a block defines the function only when the block runs, as often
// as it runs, and evaluates its defaults each time.
#[test]
fn function_definitions_in_blocks() {
    differential::compare(indoc! {"
        def pick(n: int) -> bool:
            return n > 1


        if pick(2):
            def first(x: int) -> int:
                return x + 1

            print(first(1))
        elif pick(3):
            def second(x: int) -> int:
                return x + 2

            print(second(1))
        else:
            def third(x: int) -> int:
                return x + 3

            print(third(1))

        for i in range(3):
            def scaled(x: int, by: int = i) -> int:
                return x * by

            print(scaled(10), scaled(10, 2))

        count = 0
        while count < 2:
            def step(x: int) -> int:
                return x + 1

            count = step(count)

        if True:
            def present() -> int:
                return first(5)

        print(present())


        def later() -> int:
            return first(10) + present()


        def inside(flag: bool, n: int) -> int:
            total = 0
            if flag:
                def add(x: int) -> int:
                    return x + n
            else:
                return -1
            total = add(total)
            for j in range(n):
                def times(x: int, by: int = j) -> int:
                    return x * by + 1

                total = times(total) + add(0)
            while total < 100:
                def grow(x: int) -> int:
                    return x * 2 + n

                total = grow(total)
            return total


        print(later(), inside(True, 3), inside(False, 3))
    "});
}

// A function reads a def from a module-level block through module state,
// which holds no function until the block runs.
#[test]
fn function_definitions_in_blocks_raise_until_they_run() {
    differential::compare_program_message(
        indoc! {"
            def pick(n: int) -> bool:
                return n > 1


            def use() -> int:
                return late(1)


            if pick(2):
                def late(x: int) -> int:
                    return x

            print(use())
            if pick(1):
                def never(x: int) -> int:
                    return x


            def broken() -> int:
                return never(1)


            print(broken())
        "},
        "NameError: name 'never' is not defined",
    );
}

#[test]
fn function_definitions_in_module_blocks() {
    let shapes = (
        "shapes.py",
        indoc! {"
            def pick(n: int) -> bool:
                return n > 1


            if pick(2):
                def area(x: int) -> int:
                    return x * x

            if pick(1):
                def perimeter(x: int) -> int:
                    return 4 * x
        "},
    );
    differential::compare([
        (
            "main.py",
            indoc! {"
                import shapes
                from shapes import area


                def total(x: int) -> int:
                    return shapes.area(x) + area(x)


                print(shapes.area(2), area(3), total(4))
            "},
        ),
        shapes,
    ]);
    differential::compare_program_message(
        [
            (
                "main.py",
                indoc! {"
                    import shapes

                    print(shapes.area(2))
                    print(shapes.perimeter(2))
                "},
            ),
            shapes,
        ],
        "AttributeError: module 'shapes' has no attribute 'perimeter'",
    );
    // CPython names the module's file, which lies in the test's directory.
    differential::compare_messages([
        (
            "main.py",
            indoc! {"
                from shapes import area, perimeter

                print(area(2), perimeter(2))
            "},
        ),
        shapes,
    ]);
    differential::compare_messages([
        (
            "main.py",
            indoc! {"
                import cycle
                import back

                print(back.get())
            "},
        ),
        (
            "cycle.py",
            indoc! {"
                import back


                def pick() -> bool:
                    return back.LIMIT > 9


                if pick():
                    def later() -> int:
                        return 1
            "},
        ),
        (
            "back.py",
            indoc! {"
                LIMIT = 1


                def get() -> int:
                    from cycle import later

                    return later()
            "},
        ),
    ]);
}

// A nested function or a def in a block can be passed where a function is
// expected.
#[test]
fn nested_functions_as_function_values() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        def apply(g: Callable[[int], int], x: int) -> int:
            return g(x)


        def pick(n: int) -> bool:
            return n > 1


        def outer(n: int, words: list[str]) -> list[str]:
            def middle() -> list[str]:
                def key(w: str) -> int:
                    return -len(w) * n

                def inc(v: int) -> int:
                    return v + n

                print(apply(inc, 1))
                return sorted(words, key=key)

            return middle()


        if pick(2):
            def double(v: int) -> int:
                return v * 2

            print(apply(double, 4))


        def later() -> int:
            return apply(double, 5)


        print(outer(2, ['a', 'ccc', 'bb']), later())
    "});
}

#[test]
fn nested_functions_read_current_values() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        def apply(f: Callable[[int], int], x: int) -> int:
            return f(x)


        def twice(n: int) -> int:
            k = 1

            def g() -> int:
                return k + n

            k = 2
            return g()


        def branches(flag: bool) -> int:
            if flag:
                k = 1
            else:
                k = 2

            def g() -> int:
                return k

            return g()


        def parameter(n: int) -> int:
            def g() -> int:
                return n + 1

            print(g())
            if n > 0:
                n = 10
            return g()


        def looped() -> None:
            total = 0

            def show() -> None:
                print(total)

            for i in range(3):
                total += i
                show()
            for j in range(2):
                def read() -> int:
                    return j * 10

                print(read())


        def lambdas() -> None:
            w = 2

            def run() -> int:
                return apply(lambda x: x + w, 1)

            print(run(), sorted([3, 1, 2], key=lambda v: v * w))
            w = -20
            print(run(), sorted([3, 1, 2], key=lambda v: v * w))


        def kinds() -> None:
            label = 'a'
            items = [1]
            m = 1

            def show() -> str:
                return label + str(len(items)) + str(m * 2)

            print(show())
            label = 'b'
            items = [1, 2]
            items.append(3)
            m = 2.5
            print(show())


        print(twice(1), branches(True), branches(False), parameter(1))
        looped()
        lambdas()
        kinds()
    "});
}

#[test]
fn nested_functions_passed_on_read_current_values() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        def apply(f: Callable[[int], int], x: int) -> int:
            return f(x)


        def keyed() -> None:
            sign = 1

            def key(v: int) -> int:
                return v * sign

            def add(v: int) -> int:
                return v + sign

            print(sorted([3, 1, 2], key=key), apply(add, 1))
            sign = -1
            print(sorted([3, 1, 2], key=key), apply(add, 1))


        def passthrough() -> None:
            base = 1

            def leaf() -> int:
                return base

            def middle() -> int:
                def inner() -> int:
                    return leaf() * 10
                return inner()

            print(middle())
            base = 2
            print(middle())


        keyed()
        passthrough()
    "});
}

#[test]
fn nested_functions_read_variables_bound_later() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def grand(n: int) -> int:
            def middle() -> int:
                def leaf() -> int:
                    return k * 2

                return leaf() + k

            k = n
            first = middle()
            k = n * 5
            return first * 100 + middle()


        def siblings() -> str:
            label = 'a'

            def read() -> str:
                return label

            def call() -> str:
                return read() + '!'

            first = call()
            label = 'b'
            return first + call()


        def block(flag: bool) -> int:
            if flag:
                val = 3

            def show() -> int:
                return val

            total = show() if flag else 0
            val = 4
            return total * 10 + show()


        def recursive() -> int:
            limit = 2

            def count(i: int) -> int:
                if i >= limit:
                    return i
                return count(i + 1)

            first = count(0)
            limit = 5
            return first * 10 + count(0)


        def generators() -> list[list[int]]:
            step = 1
            m = 1

            def make() -> Iterator[int]:
                return (x * step for x in range(3))

            def scale(x: int) -> int:
                return x * m

            g = make()
            h = (scale(x) for x in range(3))
            step = 100
            m = 7
            return [sorted(g), sorted(h)]


        def restored() -> int:
            r = 1

            def show() -> int:
                return r

            del r
            r = 9
            return show()


        print(grand(1), siblings(), block(True), block(False), recursive())
        print(generators(), restored())
    "});
}

#[test]
fn nested_functions_share_one_cell_per_variable() {
    differential::compare(indoc! {"
        def mixed() -> int:
            def early() -> int:
                return y

            y = 2

            def late() -> int:
                return y * 10

            def both() -> int:
                return late() + early()

            return both()


        def overwritten() -> int:
            x = 1
            x = 5

            def g() -> int:
                return x

            return g()


        print(mixed(), overwritten())
    "});
}

#[test]
fn nested_functions_read_unbound_variables() {
    differential::compare_messages(indoc! {"
        def once() -> int:
            x = 1

            def g() -> int:
                return x

            print(g())
            del x
            return g()


        print(once())
    "});
    differential::compare_messages(indoc! {"
        def early() -> int:
            def g() -> int:
                return pending

            print(g())
            pending = 1
            return pending


        print(early())
    "});
}

#[test]
fn rejects_closures_over_rebound_names() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def later() -> int:
            def g() -> int:
                return h() + m

            def h() -> int:
                return 1

            m = 1
            return g()


        def deeper() -> int:
            def g() -> int:
                def inner() -> int:
                    return 1

                return inner()

            def g() -> int:
                return 2

            if True:
                def h() -> int:
                    return 3

            return g()


        def imports() -> float:
            import math

            def root() -> float:
                return math.sqrt(4)

            return root()


        from ferropy import export


        def marked() -> int:
            @export
            def inner() -> int:
                return 1

            return inner()


        print(later(), deeper(), imports(), marked())
    "}), @"
    input.py:3:16: error[unsupported-syntax] closure over `h`, which `later` binds in a block or after the `def` is not supported
    input.py:19:9: error[unsupported-syntax] redefinition of function `g` is not supported
    input.py:30:12: error[unsupported-syntax] importing `math` from outside the source root is not supported yet
    input.py:33:16: error[unsupported-syntax] closure over `math`, which `imports` imports is not supported
    input.py:43:9: error[unsupported-syntax] export marker on a nested function is not supported
    ");
}

#[test]
fn rejects_closures_over_deleted_names() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        def sometimes(flag: bool) -> int:
            def g() -> int:
                return 1

            def h() -> int:
                return g()

            if flag:
                del g
            return h()


        def direct(flag: bool) -> int:
            def g() -> int:
                return 1

            if flag:
                del g
            return g()


        def called(f: Callable[[int], int]) -> int:
            def g() -> int:
                return f(3)

            r = g()
            del f
            return r


        print(sometimes(True), direct(True), called(abs))
    "}), @"
    input.py:9:16: error[unsupported-syntax] closure over `g`, which `sometimes` deletes is not supported
    input.py:22:12: error[possibly-unbound] calling `g` where its `def` may not have run is not supported
    input.py:27:16: error[unsupported-syntax] closure over `f`, which `called` deletes is not supported
    ");
}

// Within its own scope, a call must follow the def on every path. A def
// that runs in a block or after another def is not bound before it on every
// path, so a nested function cannot read it.
#[test]
fn nested_functions_shadowed_by_imports() {
    differential::compare([
        (
            "main.py",
            indoc! {"
                def outer() -> int:
                    def g() -> int:
                        return 2

                    def inner() -> int:
                        from helpers import g

                        return g()

                    return inner() * 10 + g()


                print(outer())
            "},
        ),
        ("helpers.py", "def g() -> int:\n    return 1\n"),
    ]);
}

#[test]
fn rejects_nested_functions_named_like_imports() {
    insta::assert_snapshot!(differential::rejected([
        (
            "main.py",
            indoc! {"
                def same(flag: bool) -> int:
                    from helpers import g

                    if flag:
                        def g() -> int:
                            return 2

                    return g()


                def grand() -> int:
                    def g() -> int:
                        return 2

                    def middle() -> int:
                        from helpers import g

                        def leaf() -> int:
                            return g()

                        return leaf()

                    return g() + middle()


                print(same(False), grand())
            "},
        ),
        ("helpers.py", "def g() -> int:\n    return 1\n"),
    ]), @"
    main.py:5:13: error[unsupported-syntax] function `g` with the name of an import is not supported
    main.py:19:20: error[unsupported-syntax] closure over `g`, which `middle` imports is not supported
    ");
}

#[test]
fn rejects_function_definitions_that_may_not_run() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from ferropy import export


        def pick(n: int) -> bool:
            return n > 1


        if pick(1):
            def maybe() -> int:
                return 1

        print(maybe())


        def local(flag: bool) -> int:
            if flag:
                def inner() -> int:
                    return 2

            return inner()


        def emptied(n: int) -> int:
            for i in range(n):
                def each() -> int:
                    return 1

            return each()


        def sibling(flag: bool) -> int:
            if flag:
                def first() -> int:
                    return 1

            def second() -> int:
                return first()

            return second()


        def branches(flag: bool) -> int:
            if flag:
                def either() -> int:
                    return 1
            else:
                def either() -> int:
                    return 2

            return either()


        def passing(flag: bool) -> list[int]:
            if flag:
                def key(v: int) -> int:
                    return v

            return sorted([1], key=key)


        while pick(3):
            def stopped() -> int:
                return 3

            break
        print(stopped())

        if pick(2):
            @export
            def marked() -> int:
                return 1

        try:
            def tried() -> int:
                return 1
        finally:
            pass
        print(tried())
        print(local(True), emptied(1), sibling(True), branches(True))
        print(passing(True))
    "}), @"
    input.py:12:7: error[possibly-unbound] calling `maybe` where its `def` may not have run is not supported
    input.py:20:12: error[possibly-unbound] calling `inner` where its `def` may not have run is not supported
    input.py:28:12: error[possibly-unbound] calling `each` where its `def` may not have run is not supported
    input.py:37:16: error[unsupported-syntax] closure over `first`, which `sibling` binds in a block or after the `def` is not supported
    input.py:47:13: error[unsupported-syntax] redefinition of function `either` is not supported
    input.py:58:28: error[possibly-unbound] passing `key` where its `def` may not have run is not supported
    input.py:66:7: error[possibly-unbound] calling `stopped` where its `def` may not have run is not supported
    input.py:70:9: error[unsupported-syntax] export marker on a function defined in a block is not supported
    input.py:73:1: error[unsupported-syntax] `try` statement is not supported yet
    ");
}

#[test]
fn function_arguments() {
    assert_translation!(indoc! {"
        import collections.abc
        from collections.abc import Callable
        from typing import Callable as TypingCallable


        def apply(g: Callable[[int, str], int], x: int) -> int:
            return g(x, 'a')


        def twice(x: int, s: str) -> int:
            return x * 2 + len(s)


        def flag(b: bool) -> bool:
            return not b


        def call_bool(g: TypingCallable[[bool], bool], b: bool) -> bool:
            return g(b)


        def relay(g: collections.abc.Callable[[int, str], int], n: int) -> int:
            if n == 0:
                return g(n, '')
            return relay(lambda v, s: g(v, s) + 1, n - 1) + apply(g, n)


        def widen(x: int, y: int = 10) -> int:
            print('widen', x, y)
            return x + y


        def use(g: Callable[[bool], int]) -> int:
            return g(True)


        def pick(g: Callable[[int], int], x: int) -> int:
            return g(x)


        def ident(x: int) -> int:
            return x


        print(apply(lambda v, s: v + 1, 3), apply(twice, 4), call_bool(flag, True))
        print(relay(twice, 3), use(widen), use(lambda b: b + 1))
        print(use(ident), pick(ident, True), pick(lambda v: v, False), pick(g=ident, x=2))
    "});
}

#[test]
fn builtin_function_arguments() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        def size(g: Callable[[str], int], s: str) -> int:
            return g(s)


        def number(g: Callable[[int], int], x: int) -> int:
            return g(x)


        def text(g: Callable[[float], str], x: float) -> str:
            return g(x)


        def words(g: Callable[[str], list[str]], s: str) -> list[str]:
            return g(s)


        def push(g: Callable[[list[int], int], None], xs: list[int]) -> None:
            g(xs, 4)


        def take(g: Callable[[list[int]], int], xs: list[int]) -> int:
            return g(xs)


        def cut(g: Callable[[str, str | None], list[str]], sep: str | None) -> None:
            print(g('a,b c', sep), 'x y'.split(sep))


        xs = [1, 2, 3]
        push(list.append, xs)
        print(size(len, 'abc'), number(abs, -4), number(round, 7), text(str, 1.5), text(repr, 2.0))
        print(words(str.split, 'a b  c'), take(list.pop, xs), xs, number(int.conjugate, 3))
        cut(str.split, None)
        cut(str.split, ',')
    "});
}

// A lambda evaluates its defaults where the code passes it, in argument
// order, and each call that passes no argument reads them.
#[test]
fn lambda_defaults() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        def side(tag: str, n: int) -> int:
            print('side', tag)
            return n


        def apply(g: Callable[[int], int], x: int) -> int:
            print('apply')
            return g(x) + g(x + 1)


        def outer(base: int) -> int:
            return apply(lambda v=side('v', base): v * 2, side('x', base))


        words = ['bb', 'a', 'ccc']
        print(apply(lambda v=side('n', 10): v + 1, side('x', 5)))
        print(apply(x=side('x', 5), g=lambda v=side('n', 10): v + 1))
        print(outer(4))
        print(sorted(words, reverse=side('r', 1) == 1, key=lambda w=side('p', 0): len(w)))
        print(sorted(words, key=lambda w=str(side('p', 2)): len(w), reverse=side('r', 1) == 1))
        print(min([3, 1, 2], key=lambda v=side('min', 0): -v))
        print(max(1, 5, 3, key=lambda v=side('max', 7): v % 4))
        xs = [3, 1, 2]
        xs.sort(key=lambda v=side('sort', 2): v % 2)
        print(xs)
    "});
}

// A nested function captures a `Callable` parameter and passes it on, and
// another module's function passes through its module or a `from` import.
#[test]
fn function_arguments_across_modules() {
    differential::compare([
        (
            "main.py",
            indoc! {"
                from collections.abc import Callable

                import helper
                from helper import triple


                def apply(g: Callable[[int], int], x: int) -> int:
                    return g(x)


                def outer(base: int, g: Callable[[int], int]) -> int:
                    def inner(v: int) -> int:
                        return v + base + g(v)

                    def nested_apply(v: int) -> int:
                        return apply(g, v)

                    return apply(inner, 1) + nested_apply(2)


                print(apply(helper.triple, 2), apply(triple, 3), outer(10, lambda v: v * 100))
                if True:
                    print(apply(lambda v: v - 1, 5))
            "},
        ),
        (
            "helper.py",
            indoc! {"
                def triple(x: int) -> int:
                    return 3 * x
            "},
        ),
    ]);
}

#[test]
fn rejects_function_arguments() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        def loose(g: Callable[..., int]) -> int:
            return g(1)


        def keep(g: Callable[[int], int]) -> int:
            h = g
            print(g)
            return h(1)


        def give(g: Callable[[int], int]) -> Callable[[int], int]:
            return g
    "}), @"
    input.py:4:14: error[unsupported-syntax] `Callable` without parameter types is not supported yet
    input.py:9:9: error[unsupported-type] `g` has type (int, /) -> int
    input.py:10:11: error[unsupported-type] `g` has type (int, /) -> int
    input.py:14:38: error[unsupported-type] `Callable[[int], int]` has type (int, /) -> int
    input.py:15:12: error[unsupported-type] `g` has type (int, /) -> int
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        def apply(g: Callable[[int], int], x: int) -> int:
            return g(x)


        print(apply(int, 1))
        print(apply(lambda *vs: 1, 2))
        print(apply(lambda v, n=1: v + n, 2))
        double = lambda v: v * 2
        print((lambda v: v)(1))
    "}), @"
    input.py:8:13: error[unsupported-operation] builtin `int` is not supported yet
    input.py:9:20: error[dynamic-type] `*vs` has type tuple[Unknown, ...]
    input.py:10:23: error[dynamic-type] `n` has type Unknown | Literal[1]
    input.py:11:10: error[unsupported-syntax] lambda is not supported yet
    input.py:12:7: error[unsupported-syntax] call of an expression other than a name or method is not supported
    input.py:12:8: error[unsupported-syntax] lambda is not supported yet
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        def lower(g: Callable[[str], str]) -> str:
            return g('A')


        def by(g: Callable[[int], float], xs: list[int]) -> list[int]:
            return sorted(xs, key=g)


        def pick(g: Callable[[int], tuple[int, str]], xs: list[int]) -> int:
            return max(xs, key=g)


        def apply(g: Callable[[int], int], x: int) -> int:
            return g(x)


        def early() -> int:
            return apply(later, 1)


        print(early(), lower(str.lower))


        def later(x: int) -> int:
            return x
    "}), @"
    input.py:21:18: error[possibly-unbound] passing `later` where its `def` may not have run is not supported
    input.py:24:22: error[unsupported-operation] method `lower` of `str` is not supported
    ");
}

#[test]
fn rejects_function_values() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(x: int) -> int:
            return x


        def outer() -> None:
            def g() -> int:
                return 1

            print(g)
            h = g


        print(f)
        print(repr(f))
        print(f.__name__)
        alias = f
    "}), @"
    input.py:9:11: error[unsupported-type] `g` has type def g() -> int
    input.py:10:9: error[unsupported-type] `g` has type def g() -> int
    input.py:13:7: error[unsupported-type] `f` has type def f(x: int) -> int
    input.py:14:12: error[unsupported-type] `f` has type def f(x: int) -> int
    input.py:15:7: error[unsupported-type] `f` has type def f(x: int) -> int
    input.py:15:7: error[unsupported-syntax] attribute access is not supported yet
    input.py:16:9: error[unsupported-type] `f` has type def f(x: int) -> int
    ");
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import shapes

                print(shapes.area)
                alias = shapes.area
            "},
        ),
        (
            "shapes.py",
            indoc! {"
                def area() -> int:
                    return 1
            "},
        ),
    ]), @"
    input.py:3:7: error[unsupported-type] `shapes.area` has type def area() -> int
    input.py:4:9: error[unsupported-type] `shapes.area` has type def area() -> int
    ");
}
