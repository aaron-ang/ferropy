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
