use indoc::indoc;

use crate::differential::{self, assert_translation};

#[test]
fn keyword_arguments() {
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
        def total(a: int, *, b: int = 0) -> int:
            return a + b


        print(total(1, b=True), total(b=2, a=False), total(True))
    "});
}

#[test]
fn print_separator_and_end() {
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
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
fn print_keywords_in_a_function() {
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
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
fn computed_defaults_widen_parameters() {
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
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
    assert_translation!([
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
        print(1, flush=True)
        print('a b'.split(sep=' '))
        print(f(**{'a': 1}))
        x = print(1, sep='-')
        print(print('a', end=''))
    "}), @"
    input.py:5:18: error[unsupported-syntax] keyword argument is not supported yet
    input.py:6:10: error[unsupported-syntax] keyword argument is not supported yet
    input.py:7:10: error[unsupported-syntax] keyword argument is not supported yet
    input.py:8:19: error[unsupported-syntax] keyword argument is not supported yet
    input.py:9:9: error[unsupported-syntax] `**` unpacking in a call is not supported
    input.py:10:14: error[unsupported-syntax] keyword argument is not supported yet
    input.py:11:18: error[unsupported-syntax] keyword argument is not supported yet
    ");
}

#[test]
fn nested_functions() {
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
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
    assert_translation!([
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

#[test]
fn rejects_closures_over_rebound_names() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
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


        def later() -> int:
            def g() -> int:
                return h() + m

            def h() -> int:
                return 1

            m = 1
            return g()


        def parameter(n: int) -> int:
            def g() -> int:
                return n

            if n > 0:
                n = 1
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


        print(twice(1), branches(True), later(), parameter(1), deeper(), imports(), marked())
    "}), @"
    input.py:5:16: error[unsupported-syntax] closure over `k`, which `twice` rebinds is not supported
    input.py:18:16: error[unsupported-syntax] closure over `k`, which `branches` rebinds is not supported
    input.py:25:16: error[unsupported-syntax] closure over `h`, which `later` binds in a block or after the `def` is not supported
    input.py:25:22: error[unsupported-syntax] closure over `m`, which `later` binds in a block or after the `def` is not supported
    input.py:36:16: error[unsupported-syntax] closure over `n`, which `parameter` rebinds is not supported
    input.py:45:13: error[unsupported-syntax] nested function is not supported yet
    input.py:50:9: error[unsupported-syntax] redefinition of function `g` is not supported
    input.py:54:13: error[unsupported-syntax] function definition inside a block is not supported
    input.py:61:12: error[unsupported-syntax] importing `math` from outside the source root is not supported yet
    input.py:64:16: error[unsupported-syntax] closure over `math`, which `imports` imports is not supported
    input.py:74:9: error[unsupported-syntax] export marker on a nested function is not supported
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
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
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
    assert_translation!([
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
    input.py:9:13: error[unsupported-syntax] lambda with variadic or keyword-only parameters is not supported
    input.py:10:23: error[dynamic-type] `n=1` has type Unknown | Literal[1]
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
    input.py:9:12: error[unsupported-operation] ordering by `float` keys with `sorted` is not supported
    input.py:13:12: error[unsupported-operation] ordering by `tuple[int, str]` keys with `max` is not supported yet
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
}
