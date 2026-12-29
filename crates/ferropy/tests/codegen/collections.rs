use indoc::{formatdoc, indoc};

use crate::differential::{self, assert_translation};

#[test]
fn dict_views_reject_targets_without_types() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> None:
            d = {}
            for k in d.keys():
                pass
    "}), @"input.py:3:9: error[dynamic-type] `k` has type Unknown");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> None:
            d = {}
            for v in d.values():
                pass
    "}), @"input.py:3:9: error[dynamic-type] `v` has type Unknown");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> None:
            d = {}
            for k, v in d.items():
                pass
    "}), @"
    input.py:3:9: error[dynamic-type] `k` has type Unknown
    input.py:3:12: error[dynamic-type] `v` has type Unknown
    ");
}

#[test]
fn dict_view_targets() {
    differential::compare(indoc! {"
        def show(d: dict[str, int], pairs: dict[str, tuple[int, int]]) -> None:
            for k, v in d.items():
                print(k, v)
            for item in d.items():
                print(item)
            for k, pair in pairs.items():
                a, b = pair
                print(k, a + b)


        show({'x': 1, 'y': 2}, {'p': (3, 4)})
    "});
}

#[test]
fn rejects_a_constant_index_past_the_end() {
    insta::assert_snapshot!(differential::rejected("print(''[0])\n"), @r#"
    input.py:1:7: error[index-out-of-bounds] Index 0 is out of bounds for string `Literal[""]` with length 0
    input.py:1:7: error[dynamic-type] `''[0]` has type Unknown
    "#);
}

#[test]
fn bubble_sort() {
    differential::compare(include_str!("../fixtures/bubble_sort.py"));
}

#[test]
fn word_count() {
    assert_translation!(include_str!("../fixtures/word_count.py"));
}

#[test]
fn list_aliasing() {
    differential::compare(indoc! {"
        def push(items: list[int], value: int) -> None:
            items.append(value)

        xs = [1, 2]
        ys = xs
        push(ys, 3)
        grid = [xs, [4]]
        grid[0].append(len(xs))
        print(xs, ys, grid)
        ys = [9]
        print(xs, ys)
        flags: list[int] = [True, 2]
        print(flags, flags[0], flags[-1])
        print(xs == [1, 2, 3, 3], [1] == [1.0], (1, 'a') == (1, 'a'))
        print(3 in xs, 7 not in xs, 'b' in 'abc', [4] in grid)
    "});
}

#[test]
fn list_extension() {
    differential::compare(indoc! {r#"
        def g() -> list[int]:
            print("g")
            return [7]

        xs = [1, 2]
        ys = xs
        xs += [3]
        xs += (4, 5)
        xs += xs
        print(xs, ys)
        names: list[str] = []
        names += "ab"
        names += {"c": 1}
        print(names)
        grid = [[1], [2]]
        grid[0] += g()
        print(grid)
        counts: dict[str, list[int]] = {"a": []}
        counts["a"] += [1]
        print(counts)
    "#});
}

#[test]
fn loop_rebinds_iterable() {
    differential::compare(indoc! {"
        xs = [1, 2]
        for x in xs:
            xs = [9]
            print(x)
        print(xs)
    "});
}

// A loop reads each number out of the list in place, while the body can
// still change the list.
#[test]
fn list_number_loops() {
    assert_translation!(indoc! {"
        xs: list[float] = [1, 2.5, True]
        for x in xs:
            print(x)
        ys = [1, 2, 3, 4]
        for y in ys:
            print(y, ys.pop())
        zs: list[int] = []
        for z in zs:
            print(z)
        for w in [100000000000000000000, -1]:
            print(w + 1)
    "});
}

#[test]
fn collection_evaluation_order() {
    differential::compare(indoc! {"
        def grow(items: list[int]) -> int:
            items.append(0)
            return len(items) - 1

        def shrink(items: list[int]) -> int:
            items.pop()
            return 7

        xs: list[int] = [1, 2, 3]
        xs.append(len(xs))
        xs[0] = xs[3]
        xs[grow(xs)] = shrink(xs)
        print(xs)
        counts = {'a': 1}
        counts['a'] += 2
        nested = [[1, 2], [3]]
        nested[0][1] += 10
        print(counts, nested, nested[0].pop(0), nested)
        for x in xs:
            if len(xs) < 6:
                xs.append(x)
        print(xs)
    "});
}

#[test]
fn tuples() {
    differential::compare(indoc! {"
        def swap(p: tuple[int, str]) -> tuple[str, int]:
            a, b = p
            return (b, a)

        t = swap((1, 'one'))
        print(t, t[0], t[-1], len(t), (1,), ())
        x, y = 1, 2
        x, y = y, x
        print(x, y)
        for a, b in [(1, 'p'), (2, 'q')]:
            print(a, b)
        for c, d in [[3, 4]]:
            print(c + d)
        for e, f in ['ab', 'cd']:
            print(e, f)
    "});
}

#[test]
fn concatenates_lists_and_tuples() {
    differential::compare(indoc! {"
        xs = [1, 2]
        ys = ['a']
        zs = xs + ys
        print(zs, xs, ys)
        print(xs + xs, len(xs + xs))
        zs.append(9)
        print(zs, xs, ys)
        ts = (1, 'b')
        us = ts + (2.5,)
        print(us, ts, ts + ts, () + ())
        print([] + [], [1] + [], [[1]] + [[2]])
        print(([1] + [2]) == [1, 2], (1, 2) + (3,) == (1, 2, 3))
    "});
}

#[test]
fn unpacking_strings_and_dicts() {
    differential::compare(indoc! {"
        def keys(d: dict[str, int]) -> str:
            first, second = d
            return first + second

        a, b = 'xy'
        print(a, b)
        d = {'k': 1, 'j': 2}
        k1, k2 = d
        print(k1, k2, keys({'p': 3, 'q': 4}))
        d['k'] = 5
        d['i'] = 6
        k3, *rest = d
        *init, c = 'abc'
        print(k3, rest, init, c)
        x, = {5}
        y, *more = frozenset([1, 2])
        print(x, len(more))
    "});
}

#[test]
fn unpacking_string_and_dict_errors() {
    differential::compare_error(indoc! {"
        def pair(s: str) -> str:
            a, b = s
            return a + b

        print(pair('xy'))
        print(pair('xyz'))
    "});
    differential::compare_error(indoc! {"
        def pair(d: dict[int, int]) -> int:
            a, b = d
            return a + b

        print(pair({1: 1, 2: 2}))
        print(pair({1: 1, 2: 2, 3: 3}))
    "});
    differential::compare_error(indoc! {"
        def pair(s: str) -> str:
            a, b = s
            return a + b

        print(pair('x'))
    "});
    differential::compare_error(indoc! {"
        def pair(s: set[int]) -> int:
            a, b = s
            return a + b

        print(pair({1, 2}))
        print(pair({1, 2, 3}))
    "});
}

#[test]
fn starred_targets() {
    differential::compare(indoc! {"
        def split(xs: list[int]) -> tuple[int, list[int]]:
            first, *rest = xs
            return first, rest

        first, *rest = [1, 2, 3, 4]
        print(first, rest, split([7, 8, 9]))
        *init, last = (1, 'two', 3.0)
        print(init, last)
        a, *middle, z = [1.5, 2.5]
        print(a, middle, z)
        x, *empty = (5,)
        empty.append(6)
        print(x, empty)
        lists: dict[str, list[int]] = {}
        n, *lists['k'] = 1, 2, 3
        print(n, lists)
        for p, *q in [(1, 2, 3), (4, 5, 6)]:
            print(p, q)
        for k, *v in {'a': 1}.items():
            print(k, v)
        for c, *cs in ['xyz', 'w']:
            print(c, cs)
        for key, *keys in [{'i': 1, 'j': 2}]:
            print(key, keys)
        b, *bs = 1, 2
        print(b, bs)
    "});
}

#[test]
fn nested_targets() {
    differential::compare(indoc! {"
        a, *(b, c) = [1, 2, 3]
        print(a, b, c)
        (d, *e), f = [1, 2, 3], 4
        print(d, e, f)
        [g, h] = 'xy'
        print(g, h)
        (i, j), (k, l) = (1, 2), [3, 4]
        print(i, j, k, l)
        ((m, n), o), p = ((1, 2), 3), 4
        print(m, n, o, p)
        pairs = [(1, (2, 3)), (4, (5, 6))]
        for q, (r, s) in pairs:
            print(q, r, s)
        for [t, u] in [[7, 8]]:
            print(t, u)
        for [c4] in 'xy':
            print(c4)
        for a5, *b5 in 'xy':
            print(a5, b5)
        for *c5, in 'xy':
            print(c5)
        for *[d5], in 'xy':
            print(d5)
        x, (y, *z) = 0, 'abc'
        print(x, y, z)
        w = 1
        (w, v), u = (w + 1, w), w
        print(w, v, u)
        ys = [0, 0, 0]
        (ys[0], b2), c2 = [1, 2], 3
        i2, (j2, ys[i2]) = 1, (2, 9)
        print(ys, b2, c2, i2, j2)
        nested: list[list[list[int]]] = [[[1, 2], [3, 4]], [[5]]]
        ((a3, b3), (c3, d3)), e3 = nested
        print(a3, b3, c3, d3, e3)
        names = {'ab': 1, 'cd': 2}
        for f3, g3 in names:
            print(f3, g3)
        for k3, (h3, i3) in {'p': (1, 2)}.items():
            print(k3, h3, i3)

        def either(x: str | list[str]) -> str:
            m3, n3 = x
            (o3, p3), q3 = x, 1
            return m3 + n3 + o3 + p3

        print(either('xy'), either(['u', 'v']))
    "});
}

#[test]
fn subscript_unpacking_targets_with_inferred_types() {
    differential::compare(indoc! {r#"
        ys = [0, 0]
        for ys[0], b in [(1, 2)]:
            print(ys, b)
        zs = ["", ""]
        zs[0], c = "xy"
        print(zs, c)
        for d, e in ["ab"]:
            print(d, e)
    "#});
}

#[test]
fn nested_target_errors() {
    differential::compare_error(indoc! {"
        def split(xs: list[list[int]]) -> int:
            (a, b), c = xs
            return a + b + c[0]

        print(split([[1, 2], [3]]))
        print(split([[1], [2]]))
    "});
    differential::compare_error(indoc! {"
        def split(xs: list[list[int]]) -> int:
            (a, b), c = xs
            return a + b + c[0]

        print(split([[1, 2, 3], [4]]))
    "});
    differential::compare_error(indoc! {"
        def split(xs: list[str]) -> str:
            (a, b), c = xs
            return a + b + c

        print(split(['abc', 'd']))
    "});
    differential::compare_error(indoc! {"
        def split(xs: list[list[int]]) -> int:
            (a, *b, c), d = xs
            return a + c

        print(split([[1, 2, 3], [4]]))
        print(split([[1], [4]]))
    "});
}

#[test]
fn starred_elements() {
    differential::compare(indoc! {"
        def grow(xs: list[int]) -> list[int]:
            return [0, *xs, 9]

        xs = [1, 2]
        t = (3, 4)
        print([*xs, *t], (*xs, 5), grow(xs), [*'ab'], [*{'k': 1}])
        print([*xs, xs.append(7), *xs])
        print((*t,), [*[]], ())
        d: dict[tuple[int, ...], str] = {(1, 2, 7): 'triple'}
        print(d[*xs])
        for v in *t, 6:
            print(v)
        a, b, c = *t, 6
        print(a, b, c)

        def join(s: str, d: dict[str, int], u: list[int] | tuple[int, int]) -> list[int | str]:
            return [*s, *d, *u]

        print(join('xy', {'k': 1}, (5, 6)), join('', {}, [7]))
        print(len({*xs, 2, *'ab', *{3}}), {*t} == {3, 4}, [*frozenset([8])])
    "});
}

#[test]
fn starred_print() {
    differential::compare(indoc! {"
        xs = [1, 2.5, True, None]
        t = ('a', [1, 'b'])
        print(*xs)
        print(*t, 0, *'hi')
        print(*[])
        print(0, *xs, xs.append(3), *xs)
        words: list[str] = []
        print(*words, *words)
    "});
}

#[test]
fn starred_target_errors() {
    differential::compare_error(indoc! {"
        def split(xs: list[int]) -> list[int]:
            a, *b, c = xs
            return b

        print(split([1, 2]))
        print(split([1]))
    "});
    differential::compare_error(indoc! {"
        words: list[str] = ['ab', 'c']
        for first, *rest, last in words:
            print(first, rest, last)
    "});
}

#[test]
fn dicts() {
    differential::compare(indoc! {r"
        d = {1: 'a', True: 'b', 1.0: 'c'}
        print(d)
        ages: dict[str, int] = {}
        ages['x'] = 1
        ages['y'] = 2
        print('x' in ages, 'z' in ages, len(ages), ages.get('z', 0))
        for k in ages:
            print(k)
        for v in ages.values():
            print(v)
        for k in ages.keys():
            print(k)
        print(ages == {'y': 2, 'x': 1})
        print('a b\x1cc'.split(), 'a,b,,c'.split(','))
    "});
}

#[test]
fn unhashable_dict_keys() {
    for source in [
        "d = {[1]: 1}\n",
        indoc! {"
            d: dict[tuple[int, list[int]], int] = {}
            d[(1, [2])] = 1
        "},
        indoc! {"
            d = {(1, 2): 1}
            print([1] in d)
        "},
        indoc! {"
            d = {1: 'a'}
            print(d.get([1]))
        "},
        indoc! {"
            d: dict[object, str] = {1: 'a'}
            print(d[[1]])
        "},
    ] {
        differential::compare_error(source);
    }
}

#[test]
fn collection_errors() {
    differential::compare_error(indoc! {"
            xs = [1]
            print(xs[5])
        "});
    differential::compare_error(indoc! {"
            xs = [1]
            xs[-2] = 0
        "});
    differential::compare_error(indoc! {"
            xs: list[int] = []
            xs.pop()
        "});
    differential::compare_error(indoc! {"
            d = {'a': 1}
            print(d['b'])
        "});
    differential::compare_error(indoc! {"
            d: dict[str, int] = {'a': 1}
            for k in d:
                d[k + 'x'] = 2
        "});
    differential::compare_error(indoc! {"
            xs = [1, 2, 3]
            a, b = xs
            print(a, b)
        "});
    differential::compare_error("print('a'.split(''))\n");
}

#[test]
fn repetition() {
    differential::compare(indoc! {r#"
        def n(k: int) -> int:
            print("n", k)
            return k

        def seq() -> list[int]:
            print("seq")
            return [1, 2]

        zeros = [0] * 3
        print(zeros, 2 * [1, "a"], [1] * 0, [1] * -5, [1, 2] * True, False * [1])
        print("ab" * 3, 2 * "é", "x" * 0, "x" * -1, "" * 5, "ab" * True)
        print((1, 2) * 2, 3 * (None,), () * 4, (1,) * -2)
        print(n(2) * seq(), seq() * n(2), n(2) * "s", "s" * n(2))
        grid = [[0]] * 3
        grid[0].append(1)
        print(grid)
        xs = [1, 2]
        alias = xs
        xs *= 2
        print(xs, alias, xs == alias)
        xs *= 1
        print(alias)
        xs *= 0
        print(alias)
        s = "ab"
        s *= 2
        print(s)
        t = (1,)
        t *= 3
        print(t)
        rows = [[1], [2]]
        row = rows[0]
        rows[0] *= 3
        print(rows, row)
        counts = [2, 3]
        print("z" * counts[1], [None] * counts[0])
        ws = [1]
        ws *= n(3)
        print(ws)
        print(("a" + "b") * (1 + 1))

        def grow(target: list[int]) -> int:
            target.append(9)
            return 2

        def flag(k: int | bool) -> list[int]:
            return [k] * k

        vs = [1]
        vs *= grow(vs)
        print(vs)
        vs *= True
        print(vs, flag(2), flag(True))
        table = {"k": [1]}
        entry = table["k"]
        table["k"] *= 3
        print(table, entry)
        words = ["ab"]
        words[0] *= 2
        print(words)
    "#});
}

#[test]
fn repetition_errors() {
    for program in [
        "print([1] * (9223372036854775807 + 1))\n",
        "print(-1000000000000000000000000000000 * [1])\n",
        "print('ab' * (9223372036854775807 + 1))\n",
        "xs = [1]\nxs *= 9223372036854775807 + 1\n",
        "print([1, 2] * 9223372036854775807)\n",
        "print((1, 2) * 9223372036854775807)\n",
        "xs = [1, 2]\nxs *= 9223372036854775807\n",
        "print('ab' * 9223372036854775807)\n",
    ] {
        differential::compare_error(program);
    }
    differential::compare(
        "print([] * 9223372036854775807, '' * 9223372036854775807, () * 9223372036854775807)\n",
    );
}

#[test]
fn rejects_too_many_targets_before_a_star() {
    let names = (0..256)
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    // CPython raises a `SyntaxError` for 256 targets before a starred target.
    insta::assert_snapshot!(differential::rejected(&*formatdoc! {"
        xs = [i for i in range(300)]
        {names}, *rest = xs
        ({names}, *rest), x = xs, 1
        [{names}, *rest] = xs
        for {names}, *rest in [xs]:
            pass
        print([rest for {names}, *rest in [xs]])
    "}), @"
    input.py:2:1: error[unsupported-syntax] more than 255 targets before a starred target is not supported
    input.py:3:1: error[unsupported-syntax] more than 255 targets before a starred target is not supported
    input.py:4:1: error[unsupported-syntax] more than 255 targets before a starred target is not supported
    input.py:5:5: error[unsupported-syntax] more than 255 targets before a starred target is not supported
    input.py:7:17: error[unsupported-syntax] more than 255 targets before a starred target is not supported
    ");
}

#[test]
fn rejects_unsupported_collections() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        xs = [1]
        xs.__len__()
    "}), @"input.py:2:1: error[unsupported-operation] method `__len__` of `list[int]` is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        a, *b, *c = 1, 2, 3
        print(a, b, c)
    "}), @"input.py:1:1: error[invalid-syntax] Two starred expressions in assignment");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def spread(u: int | list[int]) -> list[int]:
            return [*u]
    "}), @"input.py:2:14: error[not-iterable] Object of type `int | list[int]` may not be iterable");
    // `or` returns an operand, which only a `bool` can represent here.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        xs = [0, 5]
        x = xs[0] or xs[1]
        print(x)
    "}), @"input.py:2:5: error[unsupported-operation] `or` with a result of type `int` instead of `bool` is not supported");
    // ty 0.0.25 cannot finish inferring an unannotated list that is updated
    // from its own items, and reports a divergent type.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        xs = [1, 2]
        xs[0] = xs[1]
    "}), @"
    input.py:2:1: error[dynamic-type] `xs[0]` has type Divergent
    input.py:2:9: error[dynamic-type] `xs[1]` has type Divergent
    ");
}

#[test]
fn stale_item_narrowing() {
    // ty keeps a narrowed item type after a call or an alias changes the item.
    differential::compare(indoc! {"
        def f(items: list[int]) -> None:
            items[0] = 5

        xs: list[int] = [1, 2]
        xs[0] = True
        f(xs)
        print(xs[0])
        ys = xs
        xs[1] = True
        ys[1] = 7
        print(xs[1], not xs[1])
        if xs[0]:
            print('truthy')
    "});
}

#[test]
fn self_containing_list() {
    differential::compare(indoc! {"
        items: list[object] = [1]
        items.append(items)
        print(items)
    "});
}

#[test]
fn nan_identity() {
    differential::compare(indoc! {"
        big = 1e308 * 10
        x = big - big
        y = big - big
        print([x] == [x], [x] == [y], x == x, (x, 1) == (x, 1))
        print(x in [x], x in [y], x in (y, x), x in {x: 1}, y in {x: 1})
        print({x: 'a'}[x], {x: 1} == {x: 1}, {1: x} == {1: x}, {1: x} == {1: y})
        print([abs(x)] == [x], [+x] == [x], [-(-x)] == [x])
        z = complex(x, 1.0)
        print([z] == [z], [z] == [complex(x, 1.0)])
        inf = 1e308 * 10.0
        u = inf - inf
        w = -u
        print([u] == [u], [u] == [inf - inf], [w] == [w], [-w] == [u])
        c = complex(inf, inf) * 0j
        print([c] == [c], [c] == [c + 0j], c in [c], [-c] == [-c])
    "});
}

#[test]
fn nan_identity_of_parsed_and_summed_floats() {
    differential::compare(indoc! {"
        inf = float('inf')

        def show(name: str, x: float) -> None:
            print(name, x in [x], [x] == [x], [x].count(x), (x, 1) == (x, 1), x in {x: 1}, x in {x})

        def empty(x: float, none: list[float]) -> None:
            print(x in [sum(none, x)])

        show('parse', float('nan'))
        show('bytes', float(b'nan'))
        show('sum', sum([inf, -inf]))
        show('sum start', sum([inf, -inf], 0.0))
        show('sub', inf - inf)
        empty(float('nan'), [])
        a = float('nan')
        b = float('nan')
        print(a in [b], [a] == [b])
    "});
}

#[test]
fn ordering() {
    differential::compare(indoc! {r#"
        def f(tag: str, xs: list[int]) -> list[int]:
            print(tag)
            return xs

        inf = 1e400
        nan = inf - inf
        a = [1, 2, 3]
        b = [1, 2, 4]
        print(a < b, a <= b, a > b, a >= b, a < a, a <= a)
        print([1, 2] < [1, 2, 0], [1, 2, 0] > [1, 2], [] < [0], [] <= [], [0] > [])
        p: list[float] = [1.5]
        q: list[float] = [2]
        r: list[float] = [100000000000000000000]
        t: list[float] = [1e20]
        u: list[int] = [True]
        print(p < q, u < [2], q <= [2.0], r > t, r >= t, [-1] < u)
        print([nan] < [nan], [nan] <= [nan], [nan, 1] < [nan, 2])
        print([{1}] < [{1, 2}], [{1}] <= [{2}], [{1, 2}] > [{2}], [{1}] >= [{1, 2}], [{1}] < [{1}])
        same = [nan]
        print(same <= same, [same[0], 1] < [same[0], 2])
        print((1, "a") < (1, "b"), (1,) < (1, 0), ("b",) > ("a", "z"), () < (0,))
        print([[1, 2], [3]] < [[1, 2], [4]], [(1, 2)] < [(1, 3)], ((1, [2]),) < ((1, [3]),))
        print(["é"] < ["z"], ["a"] < ["ab"], ["B"] < ["a"])
        print(f("left", [1]) < f("right", [2]))
        words: list[str] = ["b", "a"]
        if words > ["a"]:
            print("greater")
        grid: list[list[int]] = [[1], [2]]
        print(grid[0] < grid[1], grid[1] >= grid[0])
        mixed: list[int | str] = [1, "a"]
        other: list[int | str] = [1, "b"]
        print(mixed < other)
    "#});
}

#[test]
fn ordering_errors() {
    for program in [
        indoc! {r#"
            xs: list[int | str] = [1, "a"]
            ys: list[int | str] = ["a"]
            print(xs < ys)
        "#},
        "print([1j] < [2j])\n",
        "print([(1, 2j)] >= [(1, 3j)])\n",
        "print([{}] > [{'a': 1}])\n",
        indoc! {"
            print([None] <= [None], [None] < [None, None])
            xs: list[int | None] = [None]
            ys: list[int | None] = [1]
            print(xs < ys)
        "},
        indoc! {"
            xs: list[list[int] | tuple[int]] = [[1]]
            ys: list[list[int] | tuple[int]] = [(1,)]
            print(xs <= ys)
        "},
    ] {
        differential::compare_error(program);
    }
}

#[test]
fn self_containing_comparison_raises_recursion_error() {
    differential::compare_error(indoc! {"
            a: list[object] = [1]
            a.append(a)
            b: list[object] = [1]
            b.append(b)
            print(a == a, a in [a], a <= a)
            print(a == b)
        "});
    differential::compare_error(indoc! {"
            a: list[object] = [1]
            a.append(a)
            b: list[object] = [1]
            b.append(b)
            print(a < b)
        "});
    // `==` finds lists of different lengths unequal without comparing their
    // elements, so ordering keeps descending into the same pair.
    differential::compare_error(indoc! {"
            a: list[object] = []
            a.append(a)
            b: list[object] = []
            b.append(b)
            b.append(0)
            print(a < b)
        "});
}

// CPython hashes deep keys without a limit, but comparing distinct keys hits
// the recursion limit near depth 1000 on 3.11.
#[test]
fn deep_tuple_keys() {
    differential::compare(indoc! {"
        def nest(depth: int, k: tuple[object, ...]) -> tuple[object, ...]:
            for _ in range(depth):
                k = (k,)
            return k


        k = nest(10000, ())
        d = {k: 1}
        print(k in d, d[k], len(d))
        e = {nest(500, ()): 2}
        print(nest(500, ()) in e, e[nest(500, ())], nest(499, ()) in e)
        f = {nest(500, ((1,), 2)): 3}
        print(nest(500, ((1,), 2)) in f, nest(500, ((1, 2),)) in f)
    "});
}

// `if items:` narrows the container, but says nothing about its items.
#[test]
fn containers_that_a_truth_test_narrows() {
    differential::compare(include_str!("../fixtures/truthy_containers.py"));
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def first(xs: list[int | None], ys: list[int | None]) -> int:
            if xs and xs[0] is not None:
                ys[0] = None
                return xs[0]
            return 3


        numbers: list[int | None] = [1]
        print(first(numbers, numbers))
    "}), @"input.py:4:16: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported");
}

#[test]
fn rejects_stale_mutable_item_projections() {
    insta::assert_snapshot!(
        differential::rejected(include_str!("../fixtures/stale_mutable_projections.py")),
        @"
    input.py:8:16: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:16:17: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:24:17: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:30:15: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    "
    );
}

#[test]
fn captured_mutable_items_keep_their_kind() {
    differential::compare(indoc! {"
        xs: list[int | str] = [1]
        alias = xs
        item = xs[0]
        if isinstance(item, int):
            alias[0] = 'new'
            print(item + 1)
        print(xs[0])

        d: dict[str, int | str] = {'key': 'old'}
        value = d.get('key')
        d['key'] = 3
        print(value, d.get('key'), xs.pop())

        values: list[int | str] = [1]
        other = values
        if isinstance(values[0], int):
            other[0] = 'changed'
            print(values[0])
    "});
}

#[test]
fn tag_aware_consumers_read_current_mutable_items() {
    differential::compare(indoc! {"
        items: list[int | str] = [1]
        alias = items
        if isinstance(items[0], int):
            alias[0] = 'changed'
            print(items[0], repr(items[0]), str(items[0]), isinstance(items[0], str))

        nested: list[list[int] | list[str]] = [[1]]
        other = nested
        if isinstance(nested[0][0], int):
            other[0] = ['nested']
            print(nested[0][0], repr(nested[0][0]), str(nested[0][0]))
    "});
}

#[test]
fn tag_aware_consumers_read_current_mutable_method_results() {
    differential::compare(indoc! {"
        table: dict[str, int | str] = {'key': 1}
        alias = table
        if isinstance(table.get('key'), int):
            alias['key'] = 'changed'
            print(table.get('key'), repr(table.get('key')), str(table.get('key')))
            print(isinstance(table.get('key'), str), table.get('key', 0))
            print(table.get('missing'), table.get('missing', 'default'))

        items: list[int | str] = [1, 'last', 'last', 'last']
        other = items
        if isinstance(items[0], int):
            other[0] = 'changed'
            print(items.pop(), repr(items.pop()), str(items.pop()), isinstance(items.pop(), str))
    "});
}

#[test]
fn index_count_and_remove_find_equal_items() {
    differential::compare(include_str!("../fixtures/sequence_search.py"));
}
