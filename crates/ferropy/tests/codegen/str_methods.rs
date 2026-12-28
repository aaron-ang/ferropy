use indoc::indoc;

use crate::differential;

#[test]
fn str_search_ascii_bounds() {
    differential::compare(indoc! {"
        s = 'hello, world'
        print(s.find('o'), s.find('o', 5), s.find('o', -3), s.find('zz'))
        print(s.find('', 4), s.find('', 99), s.find('o', None, 5), s.find('l', -5, -1))
        print(s.rfind('o'), s.rfind('o', None, 5), s.rfind('l', -5, -1), s.rfind('zz'))
        print(s.index('w'), s.rindex('l'), s.index('o', 5), s.rindex('o', 0, 5))
        print(s.count('l'), s.count('l', 3), s.count(''), s.count('l', -3, None))
        print('abc'.count('', 4), 'abc'.find('', 4), 'abc'.find('', 3), 'abc'.rfind('', 99))
        print(''.find(''), ''.count(''), ''.rfind(''), ''.startswith(''), ''.endswith(''))
        print(s.startswith('he'), s.startswith(('x', 'he')), s.endswith('ld'))
        print(s.endswith(('x', 'd'), 0, 5), s.startswith('', 99), s.startswith('o', 4, 5))
        print('aaaa'.count('aa'), 'aaaa'.rfind('aa'), 'abc'.startswith(('x', 'y')))
    "});
}

#[test]
fn str_search_code_points() {
    differential::compare(indoc! {"
        t = 'aé€😀b'
        print(t.find('€'), t.find('b'), t.rfind('é'), t.count('😀'))
        print(t.index('😀', 2), t.find('b', -1), t.find('', 5), t.rfind('a', 1))
        print(t.startswith('aé'), t.endswith(('😀b', 'x')), t.startswith('€', 2))
        print(t.count('', 2, 4), t.find('😀b', 1, 5), t.rindex('é', None, 2), t.endswith('😀', 0, 4))
        print(t.find('é', 2), t.count('€€'), t.rfind('', 3, 4), t.find('x'))
    "});
}

#[test]
fn str_search_receivers_and_arguments() {
    differential::compare(indoc! {"
        class Text:
            def __init__(self, value: str) -> None:
                self.value = value

        def make() -> str:
            return 'banana'

        class Index:
            def __index__(self) -> int:
                print('index')
                return 2

        holder = Text('banana')
        print('banana'.find('an'), make().count('a'), holder.value.rfind('a'))
        print(holder.value.find('n', Index()), 'banana'.find('n', Index(), Index()))
        print(make().startswith('ba', None, Index()))
        bounds: int | None = None
        print(holder.value.index('a', bounds), holder.value.count('a', 1, bounds))
        needle = 'n'
        print(make().find(needle, 1), make().find(needle, Index()))
    "});
}

#[test]
fn str_search_evaluation_order() {
    differential::compare(indoc! {"
        s = 'abcabc'
        print(s.find((s := 'xbc')), s)
        t = 'abcabc'
        print(t.count((t := 'a')), t)
        u = 'abcabc'
        print(u.find('c', (k := 2)), k, u.count((u := 'c')), u)
    "});
}

#[test]
fn str_search_unbound() {
    differential::compare(indoc! {"
        words = ['banana', 'apple']
        print(list(map(str.count, words, ['a', 'p'])))
        print(list(map(str.find, words, ['n', 'p'])))
        print(list(map(str.endswith, words, ['a', 'e'])))
        print(list(map(str.index, words, ['a', 'l'])))
    "});
}

#[test]
fn str_index_missing_raises() {
    differential::compare_error(indoc! {"
        print('abc'.find('b'))
        print('abc'.index('z'))
    "});
}

#[test]
fn str_rindex_missing_raises() {
    differential::compare_error(indoc! {"
        print('abc'.rindex('b', 0, 1))
    "});
}
