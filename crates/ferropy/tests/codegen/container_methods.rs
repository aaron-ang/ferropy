use indoc::indoc;

use crate::differential;

#[test]
fn list_clear_and_copy() {
    differential::compare(indoc! {"
        def empty(items: list[int]) -> list[int]:
            items.clear()
            return items

        xs = [1, 2]
        ys = xs
        xs.clear()
        print(xs, ys)
        zs = [3, 4]
        copy = zs.copy()
        zs.append(5)
        print(copy, zs, [].copy(), empty(copy), copy)
        grid = [[1], [2]]
        clone = grid[0].copy()
        grid[0].clear()
        print(grid, clone)
        names: list[str | None] = ['a', None]
        names.clear()
        print(names, names.copy())
    "});
}

#[test]
fn list_reverse() {
    differential::compare(indoc! {"
        xs = [1, 'a', 2.5]
        xs.reverse()
        print(xs)
        ys = xs
        ys.reverse()
        print(xs, [].reverse(), [7].reverse())
        empty: list[int] = []
        empty.reverse()
        print(empty)
    "});
}

#[test]
fn list_insert_clamps_and_counts_from_the_end() {
    differential::compare(indoc! {"
        xs = [1, 2]
        xs.insert(0, 0)
        xs.insert(-1, 9)
        xs.insert(100, 7)
        xs.insert(-100, 5)
        xs.insert(True, 6)
        print(xs)
        empty: list[int] = []
        empty.insert(-3, 1)
        print(empty)
        mixed: list[int | str] = [1]
        mixed.insert(1, 'a')
        mixed.insert(0, 2)
        print(mixed)
    "});
}

#[test]
fn list_insert_evaluates_arguments_before_index() {
    differential::compare(indoc! {"
        class Position:
            def __init__(self, value: int) -> None:
                self.value = value

            def __index__(self) -> int:
                print('index', self.value)
                return self.value


        def where() -> Position:
            print('where')
            return Position(1)


        def item() -> int:
            print('item')
            return 8


        xs = [1, 2, 3]
        xs.insert(where(), item())
        print(xs)
        xs.insert(Position(-1), 0)
        print(xs)
    "});
}

#[test]
fn list_insert_out_of_index_range_raises_overflow() {
    differential::compare_error(indoc! {"
        xs = [1]
        xs.insert(2 ** 70, 2)
    "});
    differential::compare_error(indoc! {"
        xs = [1]
        xs.insert(-2 ** 70, 2)
    "});
}

#[test]
fn list_extend_takes_every_iterable() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        class Count:
            def __init__(self, n: int) -> None:
                self.n = n

            def __iter__(self) -> 'Count':
                return self

            def __next__(self) -> int:
                if self.n == 0:
                    raise StopIteration
                self.n -= 1
                return self.n


        def squares(n: int) -> Iterator[int]:
            for i in range(n):
                yield i * i


        xs = [0]
        xs.extend([1, 2])
        xs.extend((3,))
        xs.extend('ab')
        xs.extend(b'\\x05')
        xs.extend(range(2))
        xs.extend({'k': 1})
        xs.extend(squares(3))
        xs.extend(Count(2))
        xs.extend(x + 100 for x in range(2))
        xs.extend([])
        xs.extend(())
        print(xs)
        names: list[str] = []
        names.extend({'only': 1}.keys())
        print(names)
        print(list(iter([1, 2])))
    "});
}

#[test]
fn list_extend_with_itself_doubles_it() {
    differential::compare(indoc! {"
        xs = [1, 2]
        ys = xs
        xs.extend(xs)
        print(xs, ys)
        xs += xs
        print(xs)
        empty: list[int] = []
        empty.extend(empty)
        empty += empty
        print(empty)
    "});
}

#[test]
fn list_extend_and_plus_equals_agree_on_iterables() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def gen() -> Iterator[str]:
            yield 'x'
            yield 'y'


        left = ['a']
        left.extend(gen())
        right = ['a']
        right += gen()
        print(left, right, left == right)
        left += ['z']
        left += (ch for ch in 'q')
        print(left)
        nums = [0]
        nums += range(1)
        nums += b'a'
        print(nums)
    "});
}

#[test]
fn list_extend_keeps_items_before_an_error() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def broken() -> Iterator[int]:
            yield 1
            yield 2
            raise ValueError('stop')


        xs = [0]
        try:
            xs.extend(broken())
        except ValueError:
            print('caught', xs)
        try:
            xs += broken()
        except ValueError:
            print('caught again', xs)
    "});
}

#[test]
fn list_extend_lets_a_generator_see_the_growth() {
    differential::compare(indoc! {"
        from collections.abc import Iterator

        xs = [0]


        def watch() -> Iterator[int]:
            for i in range(3):
                print('length', len(xs))
                yield i


        xs.extend(watch())
        print(xs)
    "});
}

#[test]
fn list_extend_takes_items_of_an_iterator_that_clears_the_list() {
    differential::compare(indoc! {"
        class Clearing:
            def __init__(self, target: list[int]) -> None:
                self.target = target
                self.step = 0

            def __iter__(self) -> 'Clearing':
                return self

            def __next__(self) -> int:
                self.step += 1
                if self.step == 2:
                    self.target.clear()
                if self.step > 3:
                    raise StopIteration
                return self.step


        xs = [9]
        xs.extend(Clearing(xs))
        print(xs)
    "});
}

#[test]
fn list_methods_on_receivers_of_other_shapes() {
    differential::compare(indoc! {"
        class Bag:
            def __init__(self) -> None:
                self.items: list[int] = [1]

        def make() -> list[int]:
            return [5, 6]

        bag = Bag()
        bag.items.extend(range(2, 4))
        bag.items.insert(0, -1)
        print(bag.items.copy(), make().copy())
        table = [[1], [2, 3]]
        table[1].reverse()
        table[0].extend(table[1])
        table[1].clear()
        print(table)
        make().clear()
        print(make().copy())
    "});
}

#[test]
fn list_methods_as_function_values() {
    differential::compare(indoc! {"
        grids = [[2, 1], [1], [1, 0]]
        copies = list(map(list.copy, grids))
        copies[0].clear()
        print(grids, copies)
        print(sorted(grids, key=list.copy))
        print(list(map(list.copy, [[3]])))
    "});
}

#[test]
fn list_clear_and_extend_run_user_code_safely() {
    differential::compare(indoc! {"
        class Noisy:
            def __init__(self, name: str) -> None:
                self.name = name

            def __del__(self) -> None:
                print('del', self.name)
                holder.clear()


        holder = [Noisy('a'), Noisy('b')]
        holder.clear()
        print('cleared', len(holder))
        holder.extend([Noisy('c')])
        holder.clear()
        print('done', len(holder))
    "});
}

#[test]
fn dict_constructor_forms() {
    differential::compare(indoc! {"
        def build(pairs: list[tuple[str, int]]) -> dict[str, int]:
            return dict(pairs, c=3)

        pairs = [('a', 1), ('b', 2)]
        print(dict(), dict({'x': 1}), dict(pairs), build(pairs))
        print(dict(pairs, a=7), dict({'a': 0}, a=1, b=2), dict(x=1, y=2))
        print(dict(**{'k': 'v'}, z='w'), dict((k, v * 2) for k, v in pairs))
    "});
}

#[test]
fn dict_update_takes_pairs_mappings_and_keywords() {
    differential::compare(indoc! {"
        d = {'a': 1}
        d.update([('b', 2)], c=3)
        d.update({'a': 9}, d=4)
        d.update(e=5)
        d.update()
        d.update(d)
        d.update(**{'f': 6})
        print(d)
        other = {'g': 7}
        d.update(other, other=8)
        print(d, other)
        d.update(sorted([('h', 0)]))
        print(d)
    "});
}

#[test]
fn dict_update_rejects_a_repeated_keyword() {
    differential::compare(indoc! {"
        d: dict[str, int] = {'a': 1}
        try:
            d.update(**{'a': 2}, a=3)
        except TypeError:
            print('repeated', d)
        print(dict(**{'x': 1}, y=2))
    "});
}

#[test]
fn dict_methods_on_aliases_copies_and_empty_dicts() {
    differential::compare(indoc! {"
        d = {'a': 1, 'b': 2}
        e = d
        d.clear()
        print(e, d.copy(), {}.copy(), {}.clear())
        f = {'k': 1}
        g = f.copy()
        f['k'] = 2
        print(f, g)
        print(f.pop('k'), f.pop('missing', 'dflt'), f)
        n: dict[str, int] = {}
        n.update(n)
        n.clear()
        print(n, n.copy())
        fresh: dict[str, int | None] = {}
        print(fresh.setdefault('a'), fresh.setdefault('b', 2), fresh)
    "});
}

#[test]
fn dict_popitem_takes_the_last_entry_first() {
    differential::compare(indoc! {"
        def drain(d: dict[str, int]) -> list[tuple[str, int]]:
            out = []
            while d:
                out.append(d.popitem())
            return out

        d = {'a': 1, 'b': 2, 'c': 3}
        k, v = d.popitem()
        print(k, v, d)
        print(drain(d), d)
        strings: dict[str, str] = {'x': 'y'}
        print(strings.popitem())
    "});
    differential::compare_error(indoc! {"
        empty: dict[int, int] = {}
        empty.popitem()
    "});
}

#[test]
fn dict_pop_and_setdefault_on_empty_dicts_follow_cpython() {
    differential::compare(indoc! {"
        empty: dict[list[int], int] = {}
        key = [1]
        print(empty.pop(key, None), empty.pop(key, 0))
        try:
            empty.pop(key)
        except KeyError:
            print('missing', empty)
        try:
            empty.setdefault(key, 3)
        except TypeError:
            print('unhashable', empty)
    "});
}

#[test]
fn dict_fromkeys_takes_any_iterable_and_a_value() {
    differential::compare(indoc! {"
        def keys() -> list[int]:
            return [3, 1, 3]

        print(dict.fromkeys('aab', 1), dict.fromkeys(range(3)))
        print(dict.fromkeys((k for k in 'xy'), 'v'), dict.fromkeys(keys(), 0))
        shared: dict[str, list[int]] = dict.fromkeys(['a', 'b'], [])
        print(shared)
    "});
    differential::compare_error(indoc! {"
        print(dict.fromkeys([[1]]))
    "});
}

#[test]
fn dict_methods_run_user_code_safely() {
    differential::compare(indoc! {"
        class Key:
            def __init__(self, n: int) -> None:
                self.n = n

            def __hash__(self) -> int:
                return 1

            def __eq__(self, other: object) -> bool:
                d.clear()
                return isinstance(other, Key) and other.n == self.n

        class Noisy:
            def __del__(self) -> None:
                d.clear()

        d: dict[Key, int] = {}
        d[Key(1)] = 1
        print(d.setdefault(Key(2), 5), len(d))

        values: dict[int, Noisy] = {1: Noisy(), 2: Noisy()}
        values.clear()
        print(len(values))
    "});
}

#[test]
fn dict_methods_change_receivers_and_items() {
    differential::compare(indoc! {"
        class Box:
            def __init__(self) -> None:
                self.items: dict[str, int] = {}

        def fill(d: dict[str, int], **extra: int) -> dict[str, int]:
            d.update(extra)
            return d

        box = Box()
        box.items.update(a=1)
        boxes = [Box()]
        boxes[0].items.update([('b', 2)])
        print(fill(box.items, c=3), boxes[0].items.pop('b'), boxes[0].items)
        nested: dict[str, dict[str, int]] = {'outer': {}}
        nested['outer'].update(x=1)
        print(nested['outer'].setdefault('y', 2), nested)
    "});
}

#[test]
fn dict_iteration_stops_at_a_clear() {
    differential::compare(indoc! {"
        d = {1: 'a', 2: 'b'}
        try:
            for k in d:
                d.clear()
        except RuntimeError:
            print('changed', d)
    "});
}

#[test]
fn container_methods_see_program_names_not_their_own_bindings() {
    differential::compare(indoc! {"
        receiver = [1]
        index = 7
        item = 'x'
        receiver.insert(0, index)
        receiver.insert(1, item)
        print(receiver, index)
        positional = {'p': 1}
        keywords = {'k': 2}
        target: dict[str, int] = {}
        target.update(positional, k=keywords['k'])
        target.update([('q', index)], k=keywords['k'] + 1)
        print(target, positional, keywords)
        print(dict(positional, z=index), dict(keywords, p=index))
    "});
}

#[test]
fn dict_takes_the_entries_of_an_object_with_keys() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        class Table:
            def __init__(self, names: list[str]) -> None:
                self.names = names

            def keys(self) -> list[str]:
                print('keys')
                return self.names

            def __getitem__(self, key: str) -> int:
                print('get', key)
                if key == 'bad':
                    raise ValueError(key)
                return len(key)


        class Fixed(Table):
            def keys(self) -> list[str]:
                return ['fixed']

            def __getitem__(self, key: str) -> int:
                return -1


        class Numbers:
            def keys(self) -> Iterator[float]:
                yield 1
                yield 2.5

            def __getitem__(self, key: float) -> str:
                return str(key)


        def build(table: Table) -> dict[str, int]:
            return dict(table, extra=9)


        print(build(Table(['x', 'yy'])), build(Fixed([])), dict(Numbers()))
        d = {'q': 0}
        d.update(Table(['x']))
        d |= Table(['zz'])
        d.update(Fixed([]), k=1)
        d.update(Table(['one']), **Fixed([]))
        print(d, dict(**Table(['kw']), other=2))
        try:
            d.update(Table(['fresh', 'bad', 'never']))
        except ValueError:
            print('caught', d)
    "});
}

#[test]
fn dict_reads_the_keys_of_an_object_one_at_a_time() {
    differential::compare(indoc! {"
        class Mapping:
            def __init__(self) -> None:
                self.names = ['a', 'b']
            def keys(self) -> list[str]:
                return self.names
            def __getitem__(self, key: str) -> int:
                self.names.clear()
                return 1
        print(dict(Mapping()))
        d: dict[str, int] = {}
        d |= Mapping()
        print(d)
        print(dict(**Mapping()))
        class Twice:
            def keys(self) -> list[str]:
                return ['x', 'x']
            def __getitem__(self, key: str) -> int:
                print('get')
                return 1
        try:
            print(dict(**Twice()))
        except TypeError:
            print('TypeError')
        def tell() -> int:
            print('tell')
            return 1
        try:
            print(dict(**{'a': 1}, a=tell(), **{'a': tell()}))
        except TypeError:
            print('TypeError')
    "});
}

#[test]
fn unpacked_keys_compare_with_the_earlier_ones() {
    differential::compare(indoc! {"
        class Key:
            def __init__(self, equal: bool, fail: bool) -> None:
                self.equal = equal
                self.fail = fail

            def __hash__(self) -> int:
                return hash('x')

            def __eq__(self, other: object) -> bool:
                if self.fail:
                    raise ValueError('eq')
                return self.equal


        class Table:
            def __init__(self, names: list[str | Key]) -> None:
                self.names = names

            def keys(self) -> list[str | Key]:
                return self.names

            def __getitem__(self, key: str | Key) -> int:
                print('get', isinstance(key, str))
                return 1


        def attempt(key: Key, form: int) -> None:
            try:
                if form == 0:
                    dict(**{'x': 1}, **{key: 2})  # ty: ignore
                elif form == 1:
                    dict(**{key: 2}, **{'x': 1})  # ty: ignore
                elif form == 2:
                    dict(x=1, **{key: 2})  # ty: ignore
                elif form == 3:
                    dict(**{key: 2}, x=1)  # ty: ignore
                elif form == 4:
                    dict(**Table(['x', key]))  # ty: ignore
                elif form == 5:
                    dict(**Table([key, 'x']))  # ty: ignore
                else:
                    dict(**{key: 2})  # ty: ignore
            except ValueError:
                print(form, 'ValueError')
            except TypeError as error:
                print(form, 'multiple values' in str(error))


        for form in range(7):
            attempt(Key(False, True), form)
            attempt(Key(True, False), form)
            attempt(Key(False, False), form)
    "});
}

#[test]
fn unpacking_a_dict_that_an_eq_changes_raises() {
    differential::compare(indoc! {"
        class Key:
            def __hash__(self) -> int:
                return hash('x')

            def __eq__(self, other: object) -> bool:
                source.clear()
                return False


        source: dict[str | Key, int] = {Key(): 1}
        try:
            dict(x=1, **source)  # ty: ignore
        except RuntimeError:
            print('RuntimeError')
    "});
}

#[test]
fn dict_setdefault_compares_each_key_once() {
    differential::compare(indoc! {"
        class Key:
            def __hash__(self) -> int:
                return 0
            def __eq__(self, other: object) -> bool:
                print('eq')
                return False
        d = {Key(): 1}
        d.setdefault(Key(), 2)
        print(len(d))
    "});
}

#[test]
fn dict_merges_keywords_before_it_adds_entries() {
    differential::compare(indoc! {"
        e: dict[str, int] = {}
        try:
            e.update([('x', 1)], **{'a': 2}, a=3)
        except TypeError:
            print(e)
        print(dict([('x', 1)], a=2, **{'b': 3}, c=4, **{'d': 5}))
    "});
}

#[test]
fn container_methods_keep_a_receiver_that_an_argument_rebinds() {
    differential::compare(indoc! {"
        def update() -> None:
            d = {'k': 1}
            e = d
            d.update(a=(d := {'n': 2})['n'])
            print(d, e)
        update()

        def insert() -> None:
            xs = [1]
            ys = xs
            xs.insert(0, (xs := [5])[0])
            print(xs, ys)
        insert()

        def extend() -> None:
            xs = [1]
            ys = xs
            xs.extend((xs := [5]))
            print(xs, ys)
            d = {'a': 1}
            e = d
            print(d.pop('b', (d := {'b': 2})['b']), d.setdefault('q', (d := {'c': 3})['c']))
            print(d, e)
        extend()
    "});
}

#[test]
fn dict_takes_every_key_of_a_generator_before_the_first_item() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        class Broken:
            def keys(self) -> Iterator[str]:
                yield 'x'
                raise ValueError('keys')

            def __getitem__(self, key: str) -> int:
                print('get', key)
                return 1


        d: dict[str, int] = {}
        try:
            d.update(Broken())
        except ValueError:
            print(d)
    "});
}

#[test]
fn dict_fromkeys_keeps_the_hashes_of_a_dict_or_set() {
    differential::compare(indoc! {"
        class Key:
            def __init__(self, n: int) -> None:
                self.n = n
                self.calls = 0

            def __hash__(self) -> int:
                self.calls += 1
                return 1

            def __eq__(self, other: object) -> bool:
                return isinstance(other, Key) and self.n == other.n


        key = Key(1)
        print(len(dict.fromkeys({key: 1})), key.calls)
        print(len(dict.fromkeys({key})), key.calls)
        other = Key(2)
        both = {key: 1, other: 2}
        other.n = 1
        print(len(both), len(dict.fromkeys(both)))
    "});
}

#[test]
fn dict_takes_the_pairs_of_an_object_without_keys() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        class Pairs:
            def __iter__(self) -> Iterator[tuple[str, int]]:
                yield ('a', 1)
                yield ('b', 2)


        d = dict(Pairs(), z=3)
        d.update(Pairs())
        d |= Pairs()
        print(d)
    "});
}

#[test]
fn dict_takes_the_entries_of_a_dict_behind_another_type() {
    differential::compare(indoc! {"
        from collections.abc import Iterable


        def either(m: dict[str, int] | list[tuple[str, int]]) -> dict[str, int]:
            d = dict(m)
            d.update(m)
            d |= m
            return d


        def pairs(m: Iterable[tuple[int, int]]) -> dict[int, int]:
            d = dict(m)
            d.update(m)
            d |= m
            return d


        print(either({'ab': 1}), either([('x', 2)]))
        print(pairs([(1, 2)]), pairs({(1, 2): 3}.keys()))
        print(len(pairs({(1, 2): 3})), pairs({(3, 4)}))
    "});
}

#[test]
fn containers_take_unions_of_classes() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator


        class Keys:
            def __init__(self, names: list[str]) -> None:
                self.names = names

            def keys(self) -> list[str]:
                print("keys")
                return self.names

            def __getitem__(self, key: str) -> int:
                if key == "bad":
                    raise KeyError(key)
                return len(key)


        class More:
            def keys(self) -> list[str]:
                return ["more"]

            def __getitem__(self, key: str) -> int:
                return 7


        class Pairs:
            def __iter__(self) -> Iterator[tuple[str, int]]:
                yield ("p", 1)


        class PairList:
            def __iter__(self) -> Iterator[tuple[str, int]]:
                yield ("q", 2)


        def pick(n: int) -> Keys | More:
            return Keys(["u"]) if n else More()


        def rows(n: int) -> Pairs | PairList:
            return Pairs() if n else PairList()


        print(dict(pick(1)), dict(pick(0)), dict(rows(1)), dict(rows(0)))
        d: dict[str, int] = {}
        d.update(pick(0))
        d.update(rows(1), z=1)
        d |= pick(1)
        d |= rows(0)
        print(d, dict(**Keys(["k"])))
        xs: list[object] = [0]
        xs.extend(rows(1))
        xs += rows(0)
        xs[:] = rows(1)
        print(xs, dict.fromkeys(rows(1), 5))
    "#});
}

#[test]
fn dict_rejects_a_union_of_a_mapping_and_an_iterable() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterator

        class Keys:
            def keys(self) -> list[str]:
                return ['a']

            def __getitem__(self, key: str) -> int:
                return 1

        class Pairs:
            def __iter__(self) -> Iterator[tuple[str, int]]:
                yield ('p', 1)

        def pick(n: int) -> Keys | Pairs:
            return Keys() if n else Pairs()

        print(dict(pick(1)))
    "}), @"input.py:17:12: error[unsupported-syntax] reading entries from an object whose class or subclass sets `keys` in another way is not supported");
}

#[test]
fn dict_rejects_an_object_with_another_kind_of_keys() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Base:
            def __init__(self) -> None:
                self.keys = 1

        class Pairs(Base):
            def __iter__(self) -> 'Pairs':
                return self

            def __next__(self) -> tuple[str, int]:
                raise StopIteration

        print(dict(Pairs()))
    "}), @"input.py:12:12: error[unsupported-syntax] reading entries from an object whose class or subclass sets `keys` in another way is not supported");
}

#[test]
fn dict_rejects_a_value_that_can_be_an_object_with_keys() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterable

        class Table:
            def keys(self) -> list[str]:
                return ['a']

        def build(pairs: Iterable[tuple[str, int]]) -> dict[str, int]:
            return dict(pairs)

        print(build([('a', 1)]))
    "}), @"input.py:8:17: error[unsupported-syntax] reading entries from a value that can be an object with `keys` is not supported");
}

#[test]
fn dict_union_builds_a_new_dict() {
    differential::compare(indoc! {"
        def merged(a: dict[str, int], b: dict[str, int]) -> dict[str, int]:
            return a | b

        a = {'x': 1, 'y': 2}
        b = {'y': 3, 'z': 4}
        print(a | b, b | a, merged(a, b), a)
        print(a | {}, {} | a, {'k': 1} | {'k': 2})
    "});
}

#[test]
fn dict_union_update_changes_the_target_in_place() {
    differential::compare(indoc! {"
        a = {'x': 1, 'y': 2}
        b = {'y': 3, 'z': 4}
        c = a
        c |= b
        print(a, c)
        c |= [('w', 9)]
        c |= ((k, v * 10) for k, v in [('g', 1)])
        print(a)
        c |= c
        a |= a
        print(a, c)
    "});
}

#[test]
fn dict_union_targets_attributes_and_items() {
    differential::compare(indoc! {"
        class Holder:
            def __init__(self) -> None:
                self.items: dict[str, int] = {}

        h = Holder()
        h.items |= {'k': 1}
        rows: list[dict[str, int]] = [{}]
        rows[0] |= {'n': 4}
        print(h.items, rows, rows[0] | {'m': 5})
    "});
}

#[test]
fn dict_union_evaluates_the_left_operand_first() {
    differential::compare(indoc! {"
        d: dict[str, int] = {'k': 1}
        e: dict[str, int] = {'p': 1}

        def grow() -> dict[str, int]:
            d['new'] = 2
            return {'z': 0}

        def clear_e() -> dict[str, int]:
            e.clear()
            return {'q': 5}

        print(d | grow(), d)
        print(e | clear_e(), e)
        d |= grow()
        print(d)
    "});
}

#[test]
fn list_extend_and_add_take_a_snapshot_of_a_list_argument() {
    differential::compare(indoc! {"
        from collections.abc import Iterable

        def extend(target: list[int], source: Iterable[int]) -> None:
            target.extend(source)

        def plus(target: list[int], source: Iterable[int]) -> None:
            target += source

        def through_union(target: list[int], source: list[int] | tuple[int, ...]) -> None:
            target.extend(source)
            target += source

        def through_object(target: list[object], source: object) -> None:
            if isinstance(source, list):
                target.extend(source)

        xs = [1, 2]
        extend(xs, xs)
        print(xs)
        plus(xs, xs)
        print(xs)
        through_union(xs, xs)
        print(xs)
        ys: list[object] = [1]
        through_object(ys, ys)
        print(ys)
        xs[1:1] = xs
        print(xs)
    "});
}

#[test]
fn list_sort_sees_a_key_that_clears_or_repeats_the_list() {
    differential::compare(indoc! {"
        xs = [3, 1, 2]

        def clear_after_append(x: int) -> int:
            xs.append(9)
            xs.clear()
            return x

        try:
            xs.sort(key=clear_after_append)
        except ValueError:
            print('clear modified')

        ys = [3, 1, 2]

        def repeat_after_append(x: int) -> int:
            global ys
            ys.append(9)
            ys *= 0
            return x

        try:
            ys.sort(key=repeat_after_append)
        except ValueError:
            print('repeat modified')

        zs = [2, 1]

        def clear_empty(x: int) -> int:
            zs.clear()
            return x

        zs.sort(key=clear_empty)
        print(zs)
    "});
}

#[test]
fn dict_evaluates_its_arguments_before_it_iterates_the_source() {
    differential::compare(indoc! {"
        from collections.abc import Iterator

        def mark() -> int:
            print('mark')
            return 1

        class K:
            def __iter__(self) -> Iterator[tuple[str, int]]:
                print('iter')
                return iter([('a', 1)])

        print(dict(K(), b=mark()))
        d = {'z': 1}
        d.update(K(), b=mark())
        print(d)
        print(dict.fromkeys(K(), mark()))
        iterable = 2
        keys = 3
        value = 4
        print(dict(K(), b=iterable), dict.fromkeys(K(), keys), dict.fromkeys(K(), value))
    "});
}

#[test]
fn augmented_assignment_takes_any_iterable_on_every_target() {
    differential::compare(indoc! {"
        from collections.abc import Iterator

        class Holder:
            items: list[int] = [0]
            table: dict[str, int] = {'a': 1}

            def __init__(self) -> None:
                self.items = [0]
                self.table = {'a': 1}

        class Bag:
            def __init__(self) -> None:
                self.lists = [[0]]

            def __getitem__(self, key: int) -> list[int]:
                return self.lists[key]

            def __setitem__(self, key: int, value: list[int]) -> None:
                self.lists[key] = value

        class Store:
            def __init__(self) -> None:
                self.maps: list[dict[str, int]] = [{'a': 1}]

            def __getitem__(self, key: int) -> dict[str, int]:
                return self.maps[key]

            def __setitem__(self, key: int, value: dict[str, int]) -> None:
                self.maps[key] = value

        def pairs() -> Iterator[tuple[str, int]]:
            yield ('g', 1)

        name = [0]
        name += range(2)
        name += {5: 6}.keys()
        name += (x for x in [7])
        holder = Holder()
        holder.items += range(2)
        holder.items += {5: 6}.keys()
        holder.items += (x for x in [7])
        Holder.items += range(3)
        rows: list[list[int]] = [[0]]
        rows[0] += range(2)
        rows[0] += (x for x in [8])
        bag = Bag()
        bag[0] += range(2)
        bag[0] += {5: 6}.keys()
        bag[0] += (x for x in [7])
        print(name, holder.items, Holder.items, rows, bag.lists)

        d = {'q': 1}
        d |= {'x': 1}.items()
        d |= ((k, 2) for k in 'pq')
        d |= pairs()
        holder.table |= {'x': 1}.items()
        holder.table |= ((k, 2) for k in 'pq')
        Holder.table |= {'z': 1}.items()
        ds: list[dict[str, int]] = [{'y': 1}]
        ds[0] |= {'y': 2}.items()
        ds[0] |= ((k, 3) for k in 'r')
        store = Store()
        store[0] |= {'x': 1}.items()
        store[0] |= ((k, 2) for k in 'pq')
        store[0] |= pairs()
        print(d, holder.table, Holder.table, ds, store.maps)
    "});
}

#[test]
fn augmented_assignment_restarts_a_custom_iterator() {
    differential::compare(indoc! {"
        from collections.abc import Iterator

        class It:
            def __init__(self) -> None:
                self.n = 0

            def __iter__(self) -> 'It':
                print('iter')
                self.n = 0
                return self

            def __next__(self) -> int:
                self.n += 1
                if self.n > 2:
                    raise StopIteration
                return self.n

        def grow(it: Iterator[int]) -> None:
            xs = [0]
            next(it)
            xs += it
            xs.extend(it)
            ys = [[0]]
            ys[0] += it
            print(xs, ys)

        class Pairs:
            def __iter__(self) -> 'Pairs':
                print('iter')
                return self

            def __next__(self) -> tuple[int, int]:
                raise StopIteration

        def merge(it: Iterator[tuple[int, int]]) -> None:
            d = {1: 2}
            d |= it
            d.update(it)
            print(d, dict(it))

        grow(It())
        merge(Pairs())
    "});
}

#[test]
fn dict_merges_every_double_star_argument_before_a_non_string_key_raises() {
    differential::compare(indoc! {"
        def g() -> int:
            print('g')
            return 1

        class M:
            def keys(self) -> list[int]:
                print('keys')
                return [1]

            def __getitem__(self, key: int) -> int:
                print('get', key)
                raise ValueError

        class N:
            def keys(self) -> list[int]:
                print('keys')
                return [1]

            def __getitem__(self, key: int) -> int:
                print('get', key)
                return 2

        try:
            print(dict(**M()))  # ty: ignore
        except ValueError:
            print('value')
        try:
            print(dict(**{1: 2}, **{'a': g()}))  # ty: ignore
        except TypeError:
            print('type')
        try:
            print(dict(**{1: 2}, **N()))  # ty: ignore
        except TypeError:
            print('type')
    "});
}

#[test]
fn unpacking_a_dict_uses_its_stored_hashes() {
    differential::compare(indoc! {r#"
        class Key:
            def __init__(self) -> None:
                self.fail = False

            def __hash__(self) -> int:
                if self.fail:
                    raise ValueError
                return 1

        key = Key()
        entries = {key: 0}
        key.fail = True
        try:
            dict(**entries)  # ty: ignore
        except TypeError:
            print("not a string")
    "#});
}

#[test]
fn pop_rejects_an_index_that_no_list_can_have() {
    differential::compare(indoc! {"
        def pop(xs: list[int], index: int) -> None:
            try:
                print(xs.pop(index))
            except OverflowError:
                print('overflow')
            except IndexError:
                print('index')


        for index in (10**100, -(10**100), 5, -5, 0):
            pop([1], index)
            pop([], index)
    "});
}
