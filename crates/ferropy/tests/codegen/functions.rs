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
