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
fn rejects_keyword_arguments_to_other_callables() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(a: int) -> int:
            return a


        print(round(2.5, ndigits=0))
        print(1, file=None)
        print(1, flush=True)
        print('a b'.split(sep=' '))
        print(f(**{'a': 1}))
    "}), @"
    input.py:5:18: error[unsupported-syntax] keyword argument is not supported yet
    input.py:6:10: error[unsupported-syntax] keyword argument is not supported yet
    input.py:7:10: error[unsupported-syntax] keyword argument is not supported yet
    input.py:8:19: error[unsupported-syntax] keyword argument is not supported yet
    input.py:9:9: error[unsupported-syntax] `**` unpacking in a call is not supported
    ");
}
