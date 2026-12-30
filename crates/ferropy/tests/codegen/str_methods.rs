use indoc::indoc;

use crate::{differential, support::Program};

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

#[test]
fn str_split_on_a_separator() {
    differential::compare(indoc! {r"
        s = 'a,b,,c'
        print(s.split(','), s.split(',', 1), s.split(',', 0), s.split(',', -1), s.split(',', 9))
        print(s.rsplit(','), s.rsplit(',', 1), s.rsplit(',', 2), s.rsplit(',', 0))
        print(s.split(sep=','), s.split(maxsplit=1, sep=','), s.rsplit(maxsplit=2, sep=','))
        print(''.split(','), ','.split(','), 'é€😀'.split('€'), '😀😀'.split('😀', 1))
        print(''.rsplit('😀'), 'a€b€'.rsplit('€', 1), 'ab'.split('ab'))
    "});
}

#[test]
fn str_split_on_whitespace() {
    differential::compare(indoc! {r"
        t = '  a b\tc\n\x1cd  '
        print(t.split(), t.split(None, 1), t.rsplit(), t.rsplit(maxsplit=1), t.split(None, 0))
        print(''.split(), '   '.split(), '   '.rsplit(None, 1), 'é€ 😀'.split())
        print('x\u00a0y\u3000z'.split(), '\u2028a\u2029'.split(), 'a b  '.split(None, 1))
    "});
}

#[test]
fn str_split_empty_separator_raises() {
    differential::compare_error(indoc! {r"
        print('abc'.split(''))
    "});
}

#[test]
fn str_splitlines_at_each_break() {
    differential::compare(indoc! {r"
        text = 'a\nb\r\nc\rd\x0be\x0cf\x1cg\x1dh\x1ei\x85j\u2028k\u2029l'
        print(text.splitlines(), text.splitlines(True))
        print(''.splitlines(), '\n'.splitlines(), 'a\n'.splitlines(True), 'a\r\n'.splitlines())
        print('a\r\n\r\nb'.splitlines(keepends=True), 'x\r'.splitlines(False))
    "});
}

#[test]
fn str_partition_and_strip() {
    differential::compare(indoc! {r"
        print('a=b=c'.partition('='), 'a=b=c'.rpartition('='), 'abc'.partition('x'), 'abc'.rpartition('x'))
        print('  a b  '.strip(), '  a b  '.lstrip(), '  a b  '.rstrip(), 'xxaxx'.strip('x'))
        print('xxaxx'.lstrip('xa'), 'xxaxx'.rstrip(None), '\t 😀 \n'.strip(), 'é€é'.strip('é'))
        print(''.strip(), 'abc'.strip(''), '\x1c a\x1f'.strip(), 'a€'.rstrip('€', ))
    "});
}

#[test]
fn str_partition_empty_separator_raises() {
    differential::compare_error(indoc! {r"
        print('abc'.rpartition(''))
    "});
}

#[test]
fn str_join_and_affixes() {
    differential::compare(indoc! {r"
        print(','.join(['a', 'b']), ''.join(['é', '€', '😀']), '-'.join(('x',)))
        empty: list[str] = []
        print('-'.join(empty), '-'.join(['x'] * 3), ','.join([c for c in 'abc']))
        print('prefix-body'.removeprefix('prefix-'), 'body.txt'.removesuffix('.txt'))
        print('abc'.removeprefix('x'), 'abc'.removesuffix(''), 'é€'.removeprefix('é'))
    "});
}

#[test]
fn str_join_takes_any_iterable() {
    differential::compare(indoc! {r"
        from collections.abc import Iterable, Iterator

        def items() -> Iterator[str]:
            print('start')
            yield 'a'
            print('next')
            yield 'b'

        def fail() -> Iterator[str]:
            yield 'a'
            raise ValueError('late')

        def glue(parts: Iterable[str]) -> str:
            return '/'.join(parts)

        print(','.join(items()), ' '.join(str(i) for i in range(3)))
        print('-'.join(map(str, [1, 2])), '+'.join({'k': 1}.keys()), '-'.join('xyz'))
        print(glue(['a']), glue(x for x in 'ab'), glue(items()))
        print('.'.join(reversed(['a', 'b'])), '.'.join(w for w in ['a', 'bb'] if len(w) > 1))
        try:
            print(','.join(fail()))
        except ValueError:
            print('late')
    "});
}

#[test]
fn str_methods_read_the_receiver_before_the_arguments_change_it() {
    differential::compare(indoc! {r"
        class Box:
            def __init__(self) -> None:
                self.text = 'abcabc'

            def change(self) -> str:
                self.text = 'zzz'
                return 'c'

            def limit(self) -> int:
                self.text = 'yyy'
                return 1

        class Words:
            def __init__(self, box: Box) -> None:
                self.box = box
                self.left = 2

            def __iter__(self) -> 'Words':
                self.box.text = 'iter'
                return self

            def __next__(self) -> str:
                if self.left == 0:
                    raise StopIteration
                self.left -= 1
                self.box.text = 'next'
                return str(self.left)

        box = Box()
        print(box.text.find(box.change()), box.text)
        box = Box()
        print(box.text.replace(box.change(), box.text), box.text)
        box = Box()
        print(box.text.split(maxsplit=box.limit(), sep=box.change()), box.text)
        box = Box()
        print(box.text.join(box.change() for _ in range(3)))
        box = Box()
        print(box.text.join(Words(box)), box.text)
    "});
}

#[test]
fn str_replace_counts_and_empty_needles() {
    differential::compare(indoc! {r"
        print('aaaa'.replace('a', 'b'), 'aaaa'.replace('aa', 'b', 1), 'abc'.replace('', '-'))
        print('abc'.replace('', '-', 2), 'abc'.replace('x', 'y'), '😀é😀'.replace('😀', '€'))
        print('a'.replace('a', 'b', 0), 'abc'.replace('b', '', -1), 'abc'.replace('', '', 9))
    "});
}

#[test]
fn str_replace_count_keyword() {
    differential::compare_since(
        "3.13",
        indoc! {r"
            print('aaaa'.replace('a', 'b', count=2), 'aaaa'.replace('a', 'c', count=1))
        "},
    );
}

#[test]
fn str_split_evaluation_order() {
    differential::compare(indoc! {r"
        s = 'a-b-c'
        print(s.split((s := 'x-y')), s)
        t = 'a-b-c'
        print(t.split(maxsplit=1, sep=(t := '-')), t)
        u = 'a-b'
        print(u.replace('-', (u := 'q')), u)
    "});
}

#[test]
fn str_split_optional_separator() {
    differential::compare(indoc! {r"
        def cut(text: str, sep: str | None) -> list[str]:
            return text.split(sep)
        print(cut('a b', None), cut('a,b', ','), 'a b'.split(None), 'a b'.split(None, 0))
        maybe: str | None = None
        print('a b'.split(maybe), 'a b'.strip(maybe), 'xax'.strip(None))
    "});
}

#[test]
fn str_pad_to_a_width() {
    differential::compare(indoc! {r"
        s = 'ab'
        print(s.center(7), s.center(7, '*'), s.center(5, '-'), s.center(1), s.center(-3))
        print(s.ljust(5, '.'), s.rjust(5, '.'), s.ljust(1), s.rjust(4, 'é'), 'é'.center(4, '€'))
        print('ab'.center(6, '😀'), ''.ljust(2), 'x'.rjust(3, '\t'), 'abc'.center(4, ' '))
        print('42'.zfill(5), '-42'.zfill(5), '+'.zfill(3), 'x'.zfill(0), ''.zfill(2), '-'.zfill(1))
        print('€'.zfill(3), '+é'.zfill(4), '--'.zfill(4))
    "});
}

#[test]
fn str_pad_fill_must_be_one_character() {
    differential::compare_error(indoc! {r"
        print('a'.center(3, 'xy'))
    "});
}

#[test]
fn str_pad_empty_fill_raises() {
    differential::compare_error(indoc! {r"
        print('a'.rjust(3, ''))
    "});
}

#[test]
fn str_pad_width_out_of_range_raises() {
    differential::compare_error(indoc! {r"
        print('a'.ljust(2 ** 70))
    "});
}

#[test]
fn str_expandtabs_columns() {
    differential::compare(indoc! {r"
        print('a\tb\tc'.expandtabs(), 'a\tbc\td'.expandtabs(4), 'ab\n\tc'.expandtabs(3))
        print('\t'.expandtabs(0), 'é\t€\t😀x'.expandtabs(2), 'a\rb\tc'.expandtabs(4))
        print('a\tb'.expandtabs(tabsize=5), 'a\t\tb'.expandtabs(-1), ''.expandtabs())
    "});
}

#[test]
fn str_pad_unbound() {
    differential::compare(indoc! {r"
        print(list(map(str.zfill, ['7', '-1'], [3, 3])))
        print(list(map(str.center, ['a'], [3])))
    "});
}

#[test]
fn str_case_ascii() {
    differential::compare(indoc! {r"
        s = 'hello WORLD, it is 2 oclock'
        print(s.upper(), s.lower(), s.swapcase(), s.capitalize(), s.title())
        print(s.casefold(), ''.upper(), ''.title(), ''.capitalize(), ''.swapcase())
        print('ab cd'.istitle(), 'Ab Cd'.istitle(), 'Ab cD'.istitle(), 'A1b'.istitle())
        print('abc'.islower(), 'aBc'.islower(), '1a'.islower(), ''.islower(), '1'.islower())
        print('ABC'.isupper(), 'A1'.isupper(), 'Aa'.isupper(), ''.isupper())
    "});
}

#[test]
fn str_case_unicode() {
    differential::compare(indoc! {r"
        print('ßé Σ'.upper(), 'ΑΣ ΣΑΣ'.lower(), 'ßÉ'.casefold(), 'ﬁx'.upper())
        print('ǆa ǆ'.title(), 'ǆa ǆ'.capitalize(), 'ßé'.capitalize(), 'éCOLE'.capitalize())
        print('ΟΔΟΣ ΑΣ'.title(), 'ΟΔΟΣ'.capitalize(), 'ΟΔΟΣ'.swapcase(), 'straße'.swapcase())
        print('Ǆa'.istitle(), 'ǅa'.istitle(), 'Éa'.istitle(), 'é'.islower(), 'É'.isupper())
        print('İ'.lower(), 'i̇'.upper(), 'ÄÖ'.islower(), 'äö'.isupper())
    "});
}

#[test]
fn str_classify_ascii() {
    differential::compare(indoc! {r"
        print('abc'.isalpha(), 'ab1'.isalpha(), ''.isalpha(), 'AbZ'.isalnum(), 'a1'.isalnum())
        print('123'.isdigit(), '1.5'.isdecimal(), ''.isdigit(), '12'.isdecimal(), '\u00b2'.isdigit())
        print('12'.isnumeric(), 'x'.isnumeric(), ''.isnumeric(), ''.isalnum(), '\t\n\x1c'.isspace())
        print('abc'.isascii(), 'é'.isascii(), ''.isascii(), ''.isprintable(), 'a b'.isprintable())
        print('a\tb'.isprintable(), 'a\u2028'.isprintable(), ' '.isspace(), ''.isspace())
        print('_a1'.isidentifier(), '1a'.isidentifier(), ''.isidentifier(), 'a-b'.isidentifier())
        print('class'.isidentifier(), 'éΩ_1'.isidentifier(), '€'.isidentifier())
    "});
}

#[test]
fn str_classify_unicode() {
    differential::compare(indoc! {r"
        print('éΩ€'.isalpha(), 'Ǆ'.isalpha(), '中文'.isalpha(), '😀'.isalpha(), 'é1'.isalnum())
        print('٣'.isdecimal(), '٣'.isdigit(), '²'.isnumeric(), '½'.isnumeric(), '²'.isdecimal())
        print('😀'.isprintable(), 'é'.isprintable(), '\u00a0'.isprintable(), '\u00a0'.isspace())
        print('\x85'.isspace(), '\u3000'.isspace(), 'ß'.isalpha(), 'ß'.isidentifier())
    "});
}

#[test]
fn str_case_and_classify_unbound() {
    differential::compare(indoc! {r"
        words = ['Beta', 'alpha', 'GAMMA']
        print(sorted(words, key=str.lower), sorted(words, key=str.casefold))
        print(list(map(str.upper, words)), list(map(str.isalpha, words)))
        print(list(map(str.title, ['a b'])), list(map(str.isdigit, ['1', 'x'])))
    "});
}

#[test]
fn str_case_on_receivers() {
    differential::compare(indoc! {r"
        class Text:
            def __init__(self, value: str) -> None:
                self.value = value

        def make() -> str:
            return 'Hello'

        holder = Text('ßx')
        print(holder.value.upper(), make().lower(), make().swapcase().isalpha())
        print(make().isalpha(), 'x'.upper(), '42'.isdigit())
    "});
}

#[test]
fn str_maketrans_forms() {
    differential::compare(indoc! {r"
        print(str.maketrans('ab', 'xy'), str.maketrans('abc', 'xyz', 'é'))
        print(str.maketrans({'a': 'AA', 98: None, 'c': 0x1F600}))
        print(str.maketrans({}), str.maketrans('', ''), str.maketrans('', '', ''))
        print(str.maketrans({'é': 'e'}) == str.maketrans({233: 101}))
    "});
}

#[test]
fn str_translate_tables() {
    differential::compare(indoc! {r"
        table = str.maketrans('aé', 'Ax', 'ß')
        text = 'aéßbé€😀a'
        print(text.translate(table), 'abc'.translate(table), ''.translate(table))
        print('xyz'.translate({120: 'X', 'y': 'no'}), 'xyz'.translate({}))
        print('abc'.translate({97: None, 98: 'BB', 99: 0x1F600}))
        print('aé€'.translate({0xE9: 'é!', 0x20AC: None}))
    "});
}

#[test]
fn str_translate_receivers_and_arguments() {
    differential::compare(indoc! {r"
        class Text:
            def __init__(self, value: str) -> None:
                self.value = value

        def make() -> str:
            return 'hello'

        def table() -> dict[int, str]:
            return {104: 'H'}

        holder = Text('hi')
        print(holder.value.translate(str.maketrans('i', 'I')), make().translate(table()))
        print('hello'.translate({108: None}), make().translate({}))
    "});
}

#[test]
fn str_translate_through_getitem() {
    differential::compare(indoc! {r"
        class Table:
            def __init__(self) -> None:
                self.text = 'abcd'

            def __getitem__(self, key: int) -> str | int | None:
                self.text = 'changed'
                if key == 97:
                    return None
                if key == 98:
                    raise LookupError('b')
                if key == 99:
                    raise IndexError('c')
                return 'zz'

        class Failing:
            def __getitem__(self, key: int) -> str:
                raise ValueError(key)

        table = Table()
        print(table.text.translate(table), table.text)
        print('\x00\x01\x02'.translate(['a', 'b']), '\x00é'.translate(('a',)))
        try:
            print('a'.translate(Failing()))
        except ValueError:
            print('value error')
    "});
}

#[test]
fn str_translate_evaluates_the_receiver_first() {
    differential::compare(indoc! {"
        class Table:
            def __getitem__(self, key: int) -> str:
                return 'z'

        def text() -> str:
            print('text')
            return 'a'

        def items() -> list[str]:
            print('items')
            return ['b']

        def table() -> Table:
            print('table')
            return Table()

        print(text().translate(items()), text().translate(table()))
    "});
}

#[test]
fn methods_convert_only_integer_arguments_with_index() {
    differential::compare(indoc! {"
        from collections.abc import Iterator

        class Both:
            def __index__(self) -> int:
                print('index')
                return 1

            def __getitem__(self, key: int) -> str:
                return 'z'

        class Parts:
            def __index__(self) -> int:
                print('index')
                return 1

            def __iter__(self) -> Iterator[str]:
                yield 'a'
                yield 'b'

        class Chunks:
            def __index__(self) -> int:
                print('index')
                return 1

            def __iter__(self) -> Iterator[bytes]:
                yield b'a'
                yield b'b'

        both = Both()
        print('é'.translate(both), '-'.join(Parts()), b'-'.join(Chunks()))
        print('a b c'.split(' ', both), 'aaa'.replace('a', 'b', both), '\\t|'.expandtabs(both))
        print('a'.center(both), 'a'.ljust(both), 'a'.rjust(both), '1'.zfill(both))
        print('aa'.startswith('a', both, both), 'aa'.count('a', both), 'aa'.rsplit('a', both))
        print(bytes(both), b'\\x01'.find(both), b'aa'.count(b'a', both), b'ab'.hex(':', both))
        print(b'a b c'.split(maxsplit=both, sep=b' '), b'aa'.replace(b'a', b'b', both))
    "});
}

#[test]
fn methods_take_objects_of_several_classes() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        class Left:
            def __init__(self) -> None:
                self.text = 'left'

            def __index__(self) -> int:
                print('left index')
                return 2

            def __getitem__(self, key: int) -> str:
                return 'l'

            def __iter__(self) -> Iterator[str]:
                yield 'a'
                yield 'b'


        class Right:
            def __init__(self) -> None:
                self.text = 'right'

            def __index__(self) -> int:
                print('right index')
                return 3

            def __getitem__(self, key: int) -> int | None:
                return None if key == 97 else key + 1

            def __iter__(self) -> Iterator[str]:
                yield 'c'


        def make(left: bool) -> Left | Right:
            print('make')
            return Left() if left else Right()


        def use(both: Left | Right) -> None:
            print('ab'.translate(both), '-'.join(both), both.text.upper())
            print('banana'.find('a', both), 'banana'.count('a', both, both))
            print('banana'.startswith('na', both), 'aaaa'.replace('a', 'b', both))
            print('a b c d'.split(maxsplit=both, sep=' '), 'a'.center(both), '1'.zfill(both))
            print(b'banana'.find(b'a', both), b'aaaa'.replace(b'a', b'b', both), bytes(both))


        use(Left())
        use(Right())
        one: Left | Right = Left()
        print('ab'.translate(one), '-'.join(one), 'a'.ljust(one) + '|')
        print('ab'.translate(make(True)), 'ab'.translate(make(False)))
        print('-'.join(make(False)), 'aaaa'.rsplit('a', make(True)))
    "});
}

#[test]
fn str_translate_booleans_and_maketrans_of_an_instance() {
    differential::compare(indoc! {r"
        print('a\x01'.translate({97: True, True: 'q'}), str.maketrans({True: 'x'}))
        text = 'abc'
        print('a'.maketrans('a', 'b'), text.maketrans({'a': 1}), text)
    "});
}

#[test]
fn str_maketrans_as_a_function_value() {
    differential::compare(indoc! {"
        print(list(map(str.maketrans, ['a', 'bc'], ['b', 'de'])))
        print(list(map(str.maketrans, ['a'], ['b'], ['c'])))
        tables: list[dict[str, str]] = [{'a': 'b'}, {'c': 'dd'}]
        print(list(map(str.maketrans, tables)))
    "});
}

#[test]
fn str_translate_value_errors() {
    differential::compare_error(indoc! {r"
        print('a'.translate({97: 0x110000}))
    "});
}

#[test]
fn str_maketrans_length_errors() {
    differential::compare_error(indoc! {r"
        print(str.maketrans('ab', 'x'))
    "});
}

#[test]
fn str_maketrans_key_errors() {
    differential::compare_error(indoc! {r"
        print(str.maketrans({'ab': 'x'}))
    "});
}

#[test]
fn str_methods_on_every_short_string() {
    differential::compare(Program::fixture("exhaustive", "str_methods.py"));
}
