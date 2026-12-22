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
