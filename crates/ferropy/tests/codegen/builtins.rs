use indoc::indoc;

use crate::differential;

const ITERABLES: &str = indoc! {"
    from collections.abc import Iterable, Iterator


    class Count:
        def __init__(self, n: int) -> None:
            self.n = n

        def __iter__(self) -> Iterator[int]:
            for i in range(self.n):
                yield i * 10


    class Cursor:
        def __init__(self, n: int) -> None:
            self.n = n
            self.i = 0

        def __iter__(self) -> 'Cursor':
            return self

        def __next__(self) -> int:
            if self.i >= self.n:
                raise StopIteration
            self.i += 1
            return self.i


    class Holder:
        def __init__(self, n: int) -> None:
            self.n = n

        def __iter__(self) -> Cursor:
            return Cursor(self.n)


    def copies(values: Iterable[int]) -> list[int]:
        return list(values)


    def items(values: Iterable[int]) -> tuple[int, ...]:
        return tuple(values)


    def pick(flag: bool) -> list[int] | tuple[int, ...]:
        if flag:
            return [1, 2]
        return (3, 4)


    def has_true(values: Iterable[int]) -> bool:
        return any(values)


    def every(values: Iterable[int]) -> bool:
        return all(values)
"};

fn program(body: &str) -> String {
    format!("{ITERABLES}\n\n{body}")
}

#[test]
fn lists_from_every_iterable() {
    differential::compare(&program(indoc! {"
        xs = [1, 2]
        gen = (x * 3 for x in range(3))
        print(list(xs), list(range(3)), list('ab'), list(b'ab'))
        print(list({'a': 1, 'b': 2}), list({3: 1}.keys()), list({3: 1}.values()))
        print(list({3: 1}.items()), list(frozenset({7})), list({5}))
        print(next(gen), list(gen), list(gen))
        print(list(Count(3)), list(Holder(2)), list(copies(Count(2))))
        print(list(copies(xs)), list(copies(range(2))), list(items((4, 5))))
    "}));
}

#[test]
fn tuples_from_every_iterable() {
    differential::compare(&program(indoc! {"
        gen = (x for x in 'xy')
        print(tuple([1, 2]), tuple('ab'), tuple(b'ab'), tuple({'a': 1}))
        print(tuple({3: 1}.values()), tuple({3: 1}.items()), tuple(range(2)))
        print(tuple({5}), tuple(frozenset({7})), tuple(gen), tuple(Count(2)))
        print(tuple(Holder(1)), tuple(items(range(3))), tuple(copies([8])))
    "}));
}

#[test]
fn empty_lists_and_tuples() {
    differential::compare(&program(indoc! {"
        print(list(), tuple(), list([]), tuple(()), list(''), tuple(''))
        print(list(()), tuple([]), list(x for x in range(0)), tuple(Count(0)))
        xs = list()
        xs.append(1)
        ts = tuple()
        print(xs, ts, len(ts) + len(xs))
    "}));
}

#[test]
fn lists_and_tuples_from_a_union() {
    differential::compare(&program(indoc! {"
        print(list(pick(True)), tuple(pick(False)), list(pick(False)))
        value = pick(True)
        print(tuple(value), list(value))


        def boxed(count: Count | list[int]) -> list[int]:
            return list(count)


        print(boxed(Count(2)), boxed([1]))
        rows: list[list[int] | tuple[int, ...]] = [[0], (1, 2), []]
        print(max(rows, key=any), min(rows, key=all), max([[1], [2, 3]], key=sum))
    "}));
}

#[test]
fn lists_are_copies_and_tuples_are_shared() {
    differential::compare(&program(indoc! {"
        xs = [1, 2]
        ys = list(xs)
        ys.append(3)
        zs = list(ys)
        zs[0] = 9
        print(xs, ys, zs)
        t = (1, 2)
        u = tuple(t)
        print(t == u, tuple(xs), list(t))
    "}));
}

#[test]
fn iteration_errors_stop_the_build() {
    differential::compare(&program(indoc! {"
        class Flaky:
            def __init__(self) -> None:
                self.i = 0

            def __iter__(self) -> 'Flaky':
                return self

            def __next__(self) -> int:
                self.i += 1
                if self.i == 3:
                    raise ValueError('third item')
                if self.i > 4:
                    raise StopIteration
                return self.i


        flaky = Flaky()
        try:
            print(list(flaky))
        except ValueError as err:
            print('caught', err, flaky.i)
        flaky = Flaky()
        try:
            print(tuple(flaky))
        except ValueError as err:
            print('caught', err, flaky.i)
    "}));
}

#[test]
fn a_source_that_changes_while_it_is_read() {
    differential::compare(&program(indoc! {"
        class Appender:
            def __init__(self, xs: list[int]) -> None:
                self.xs = xs
                self.i = 0

            def __iter__(self) -> 'Appender':
                return self

            def __next__(self) -> int:
                if self.i >= 3:
                    raise StopIteration
                self.i += 1
                self.xs.append(self.i * 100)
                return self.i


        xs = [1]
        print(list(Appender(xs)), xs)
        print(tuple(Appender(xs)), len(xs))
        ys = [5, 6]
        print(list(ys), list(ys))
    "}));
}

#[test]
fn rejects_starred_list_and_tuple_arguments() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        xs = [1, 2]
        print(list(*xs), tuple(*xs))
    "}), @"
    input.py:2:12: error[unsupported-syntax] starred argument is not supported yet
    input.py:2:24: error[unsupported-syntax] starred argument is not supported yet
    ");
}

#[test]
fn any_and_all_over_every_iterable() {
    differential::compare(&program(indoc! {"
        print(any([0, 2]), all([1, 2]), any(()), all(()), any(''), all('a'))
        print(any(b'\\x00\\x01'), all(b'\\x01'), any({0: 1}), all({0: 1}))
        print(any({0: 1}.keys()), all({1: 0}.values()), any(range(0)), all(range(1, 3)))
        print(any({0}), all(frozenset({1})), any(set()), all({0}))
        print(any(x > 3 for x in range(3)), all(x < 3 for x in range(3)))
        print(any(Count(0)), all(Count(2)), any(Count(2)), any(Holder(2)), all(Holder(2)))
        print(has_true(range(0)), has_true([0, 0, 1]), every(copies([])), every(items((1,))))
        print(any(pick(False)), all(pick(True)), any(pick(True)), any(Cursor(0)))
    "}));
}

#[test]
fn any_and_all_read_a_stored_generator_up_to_the_decision() {
    differential::compare(&program(indoc! {"
        gen = (x - 1 for x in range(3))
        print(any(gen), list(gen))
        rest = (x for x in range(4))
        print(all(rest), list(rest))
        first = (x for x in range(3))
        print(any(x > 0 for x in first), list(first))
        second = (x for x in range(4))
        print(all(x < 2 for x in second), list(second))
    "}));
}

#[test]
fn any_and_all_stop_reading_objects_at_the_decision() {
    differential::compare(&program(indoc! {"
        class Ticks:
            def __init__(self) -> None:
                self.i = 0

            def __iter__(self) -> 'Ticks':
                return self

            def __next__(self) -> int:
                self.i += 1
                print('tick', self.i)
                if self.i > 4:
                    raise StopIteration
                return self.i - 2


        print(any(Ticks()))
        print(all(Ticks()))
    "}));
}

#[test]
fn any_and_all_raise_what_iteration_raises() {
    differential::compare(&program(indoc! {"
        class Flaky:
            def __init__(self) -> None:
                self.i = 0

            def __iter__(self) -> 'Flaky':
                return self

            def __next__(self) -> int:
                self.i += 1
                if self.i == 2:
                    raise ValueError('second item')
                return 0


        flaky = Flaky()
        try:
            print(any(flaky))
        except ValueError as err:
            print('caught', err, flaky.i)
        flaky = Flaky()
        try:
            print(all(flaky))
        except ValueError as err:
            print('caught', err, flaky.i)
    "}));
}

#[test]
fn any_and_all_call_bool_of_objects() {
    differential::compare(&program(indoc! {"
        class Plain:
            def __bool__(self) -> bool:
                print('bool')
                return False


        class Sized:
            def __len__(self) -> int:
                return 2


        class Stubborn:
            def __bool__(self) -> bool:
                raise KeyError('no truth')


        print(any([Plain(), Sized()]), all([Plain(), Sized()]))
        print(all([Sized(), Plain()]))
        try:
            print(any([Stubborn()]))
        except KeyError as err:
            print('caught', err)
        try:
            print(all([Stubborn()]))
        except KeyError as err:
            print('caught', err)
    "}));
}

#[test]
fn rejects_starred_any_and_all_arguments() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        rows = [[1, 2]]
        print(any(*rows), all(*rows))
    "}), @"
    input.py:2:11: error[unsupported-syntax] starred argument is not supported yet
    input.py:2:23: error[unsupported-syntax] starred argument is not supported yet
    ");
}

#[test]
fn sums_over_every_iterable() {
    differential::compare(&program(indoc! {"
        xs = [1, 2]
        gen = (x * 3 for x in range(3))
        print(sum(xs), sum(range(4)), sum(b'ab'), sum((4, 5)))
        print(sum({'a': 1, 'b': 2}.values()), sum({3, 4}), sum(frozenset({7})))
        print(sum(x for x in range(4) if x), sum(gen), sum(gen))
        print(sum(Count(3)), sum(Holder(2)), sum(copies(Count(2))))
        print(sum(copies(xs)), sum(items((4, 5))), sum(pick(True)), sum(pick(False)))


        def total(values: Iterable[int]) -> int:
            return sum(values)


        print(total(xs), total(range(4)), total(x for x in xs), total(Count(3)))
    "}));
}

#[test]
fn sums_with_a_start_and_an_empty_source() {
    differential::compare(&program(indoc! {"
        empty: list[int] = []
        floats: list[float] = []
        flags: list[bool] = []
        complexes: list[complex] = []
        print(sum(empty), sum(range(0)), sum(empty, 7), sum(range(3), 7))
        print(sum([1, 2], 10), sum([1, 2], start=10), sum(floats, 0.5))
        print(sum([1.5], 0.25), sum([1, 2], start=0.5), sum(flags, True))
        print(sum([True, True], False), sum([1, 2], True), sum(complexes, 1j))
        print(sum([1j, 2.0], 0j), sum((1j, 2j)))
    "}));
}

#[test]
fn sums_floats_with_compensation() {
    differential::compare(&program(indoc! {"
        tiny = 2 ** -53
        print(sum([1.0, tiny, tiny]), sum([0.1] * 10), sum([1e100, 1.0, -1e100]))
        print(sum([1e308, 1e308, -1e308]), sum([1.0, float('inf'), -float('inf')]))
        print(sum([1.0, float('nan'), 2.0]), sum([-0.0, -0.0]), sum([-0.0], 0.0))
        print(sum([1.0, tiny, tiny, 1j]), sum([1e100, 1.0, -1e100, 10 ** 30]))
        print(sum([0.1, 0.2, 0.3, 1e-17, 1e-17, 5, True]), sum([1.5, 2, 3], 0.5))
        print(sum([1j, 1e100, 1.0, -1e100]), sum([1e100, 1.0, -1e100], 0j))
        print(sum([1j, tiny, tiny, tiny]), sum([1.0, tiny, tiny], 1j))
        print(sum([0.5, 10**16, -(10**16)]), sum([0.5 + 0j, 10**16, -(10**16)]))
        print(sum([0.5, 10**30, 0.1, -(10**30)]), sum([0.5, True, 1e16, 1.0, -1e16]))
        print(sum([True, 1e16, 1.0, -1e16], 0.5), sum([2**63, 1e16, 1.0, -1e16]))
    "}));
}

#[test]
fn sums_lists_and_tuples() {
    differential::compare(&program(indoc! {"
        rows: list[list[int]] = [[1], [2, 3], []]
        empty_rows: list[list[int]] = []
        pairs: list[tuple[int, int]] = [(1, 2), (3, 4)]
        print(sum(rows, []), sum(empty_rows, []), sum(pairs, ()))
        print(sum(rows, [9]), sum(pairs, (0,)))
        start = [0]
        joined = sum(rows, start)
        joined.append(4)
        print(joined, start, rows)
        same = sum(empty_rows, start)
        same.append(5)
        print(start)
    "}));
}

#[test]
fn sums_objects_with_add_and_radd() {
    differential::compare(&program(indoc! {"
        class Money:
            def __init__(self, cents: int) -> None:
                self.cents = cents

            def __add__(self, other: 'Money') -> 'Money':
                return Money(self.cents + other.cents)

            def __radd__(self, other: int) -> 'Money':
                print('radd', other)
                return Money(other + self.cents)

            def __str__(self) -> str:
                return str(self.cents)


        wallet = [Money(1), Money(2), Money(3)]
        print(sum(wallet, Money(10)).cents)
        print(sum(wallet))
        empty_wallet: list[Money] = []
        print(sum(empty_wallet, Money(5)))
    "}));
}

#[test]
fn sums_objects_of_an_iterator_object_from_a_start() {
    differential::compare(indoc! {r#"
        class Length:
            def __init__(self, value: int) -> None:
                self.value = value

            def __add__(self, other: "Length") -> "Length":
                return Length(self.value + other.value)


        class Lengths:
            def __init__(self) -> None:
                self.last = 0

            def __iter__(self) -> "Lengths":
                return self

            def __next__(self) -> Length:
                if self.last == 2:
                    raise StopIteration
                self.last += 1
                return Length(self.last)


        print(sum(Lengths(), start=Length(5)).value)
    "#});
}

#[test]
fn sums_start_once_and_in_order() {
    differential::compare(&program(indoc! {"
        def trace(label: str, value: int) -> int:
            print(label)
            return value


        def values() -> list[int]:
            print('iterable')
            return [1, 2]


        print(sum(values(), trace('start', 10)))
        print(sum((trace('item', i) for i in range(2)), trace('start', 1)))
    "}));
}

#[test]
fn sums_raise_what_iteration_raises() {
    differential::compare(&program(indoc! {"
        class Flaky:
            def __init__(self) -> None:
                self.i = 0

            def __iter__(self) -> 'Flaky':
                return self

            def __next__(self) -> int:
                self.i += 1
                if self.i == 2:
                    raise ValueError('second item')
                return 1


        flaky = Flaky()
        try:
            print(sum(flaky))
        except ValueError as err:
            print('caught', err, flaky.i)
    "}));
}

#[test]
fn rejects_sums_of_mixed_results() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        rows: list[list[int]] = [[1]]
        print(sum(rows, 0))
    "}), @"
    input.py:2:7: error[unsupported-operation] `sum` of `list[int] | Literal[0]` values is not supported
    ");
}

#[test]
fn sums_long_lists_of_floats_of_mixed_size_and_sign() {
    differential::compare(&program(indoc! {"
        values = [((i * 7919) % 1000 - 500) / 3.0 * 10.0 ** (i % 9 - 4) for i in range(200)]
        print(sum(values), sum(values, 0.5), sum(values[::-1]))
        signed = [values[i] if i % 2 else -values[i] for i in range(200)]
        print(sum(signed), sum(signed, 1j))
    "}));
}

#[test]
fn sums_past_a_machine_word() {
    differential::compare(&program(indoc! {"
        print(sum([2**63 - 1, 1, -1]), sum([-(2**63), -1, 5]), sum([True, 2**64]))
        print(sum([10**30, 0.1, 0.2, 0.3]), sum([0.1] * 10, 2**63), sum([0.1] * 10, True))
    "}));
}

#[test]
fn sum_rejects_text_starts_and_reads_names_it_also_uses() {
    differential::compare(&program(indoc! {"
        try:
            print(sum(['a'], ''))
        except TypeError:
            print('TypeError')
        try:
            print(sum([b'a'], b''))
        except TypeError:
            print('TypeError')
        iterable = 5
        start = [1, 2]
        total = 3
        print(sum(start, iterable), sum([total], start=iterable))
    "}));
}

#[test]
fn rejects_sum_as_a_function_value_beside_radd() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Money:
            def __radd__(self, other: int) -> int:
                return other


        print(sorted([[1], [2]], key=sum))
    "}), @"input.py:6:30: error[unsupported-operation] `sum` as a function value in a program that defines `__radd__` is not supported");
}

#[test]
fn a_set_or_dict_that_changes_while_it_is_read() {
    differential::compare(&program(indoc! {"
        class Item:
            def __init__(self) -> None:
                self.values: set[Item] = set()
                self.names: dict[Item, int] = {}

            def __bool__(self) -> bool:
                self.values.clear()
                self.names[Item()] = 2
                return False


        item = Item()
        item.values.add(item)
        try:
            print(any(item.values))
        except RuntimeError:
            print('RuntimeError')
        item.names[item] = 1
        try:
            print(any(item.names))
        except RuntimeError:
            print('RuntimeError')
    "}));
}

#[test]
fn sum_starts_its_pass_after_the_start_is_evaluated() {
    differential::compare(&program(indoc! {"
        class Traced:
            def __iter__(self) -> 'Traced':
                print('iter')
                return self

            def __next__(self) -> int:
                raise StopIteration


        class Broken:
            def __iter__(self) -> Iterator[str]:
                raise ValueError('iteration')


        def start() -> int:
            print('start')
            return 0


        def total(values: Iterable[str]) -> str:
            return sum(values, '')


        print(sum(Traced(), start()))
        print(sum(iter(Traced()), start()))
        try:
            print(total(Broken()))
        except ValueError as error:
            print(error)
    "}));
}

#[test]
fn sum_as_a_function_value() {
    differential::compare(&program(indoc! {"
        from collections.abc import Callable


        def one(function: Callable[[list[int]], int]) -> int:
            return function([1, 2])


        def two(function: Callable[[list[int], int], int]) -> int:
            return function([1, 2], 10)


        def join(function: Callable[[list[list[int]], list[int]], list[int]]) -> list[int]:
            return function([[1], [2]], [0])


        print(one(sum), two(sum), join(sum))
    "}));
}

#[test]
fn character_and_radix_builtins() {
    differential::compare(indoc! {"
        class Index:
            def __init__(self, value: int) -> None:
                self.value = value

            def __index__(self) -> int:
                return self.value


        class Label:
            def __repr__(self) -> str:
                return 'caf\\u00e9 \\U0001f600'


        print(ord('A'), ord('\\u00e9'), ord('\\U0001f600'), ord(b'A'), ord(b'\\xff'))
        print(chr(65), chr(0xe9), chr(0x1f600), chr(True), chr(Index(97)))
        print(bin(0), bin(42), bin(-42), bin(True), bin(False), bin(Index(15)), bin(1 << 80))
        print(oct(0), oct(42), oct(-42), oct(True), oct(Index(15)), oct(1 << 80))
        print(hex(0), hex(42), hex(-42), hex(True), hex(Index(255)), hex(-(1 << 80)))
        print(ascii('hello'), ascii('caf\\u00e9'), ascii('\\U0001f600'), ascii(Label()), ascii([1, 'é']))
        print(list(map(ord, ['a', 'b', 'c'])), list(map(chr, [97, 98, 99])))
        print(list(map(hex, [0, 10, 255])), list(map(ascii, ['a', 'é'])))
        fn = ascii
        print(fn('caf\\u00e9'))
    "});
}

#[test]
fn character_builtin_errors() {
    differential::compare(indoc! {"
        for s in ['', 'ab']:
            try:
                ord(s)
            except TypeError:
                print('ord str TypeError')
        for b in [b'', b'ab']:
            try:
                ord(b)
            except TypeError:
                print('ord bytes TypeError')
        for n in [-1, 0x110000, 1 << 100, -(1 << 100)]:
            try:
                chr(n)
            except (ValueError, OverflowError) as err:
                print('chr', type(err).__name__)
    "});
}

#[test]
fn divmod_pow_and_round_builtins() {
    differential::compare(indoc! {"
        class Box:
            def __init__(self, n: int) -> None:
                self.n = n

            def __pow__(self, other: int) -> int:
                return self.n * other + 1


        print(divmod(7, 3), divmod(-7, 3), divmod(7, -3), divmod(-7, -3))
        print(divmod(True, True), divmod(False, 3), divmod(1 << 80, 1 << 40))
        print(divmod(7.5, 2.5), divmod(-7.5, 2.5), divmod(7, 2.5), divmod(7.5, 2))
        print(pow(2, 10), pow(2, -2), pow(2.5, 2), pow(1j, 2), pow(Box(3), 4))
        print(pow(2, 3, 5), pow(2, 3, -5), pow(0, 0, 5), pow(0, 0, -5))
        print(pow(2, -1, 5), pow(2, -1, -5), pow(3, -3, 11), pow(0, -1, 1), pow(0, -1, -1))
        print(pow(1 << 80, 1 << 40, 997), pow(2, 3, None))
        print(pow(base=2, exp=5, mod=7), pow(exp=3, base=2), pow(2, mod=5, exp=3))
        print(round(3.5, None), round(number=3.5, ndigits=None), round(ndigits=2, number=3.14159))
        opt: int | None = None
        print(round(3.5, opt), pow(2, 3, opt))
        opt = 2
        print(round(3.14159, opt), pow(2, 3, opt))
    "});
}

#[test]
fn divmod_and_pow_errors() {
    differential::compare(indoc! {"
        try:
            divmod(1, 0)
        except ZeroDivisionError:
            print('divmod int zero')
        try:
            divmod(1.0, 0.0)
        except ZeroDivisionError:
            print('divmod float zero')
        try:
            pow(2, 3, 0)
        except ValueError:
            print('pow mod zero')
        try:
            pow(2, -1, 4)
        except ValueError:
            print('pow not invertible')
        try:
            pow(0, -1, 5)
        except ValueError:
            print('pow zero not invertible')
    "});
}
