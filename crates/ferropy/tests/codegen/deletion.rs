use indoc::{formatdoc, indoc};

use crate::differential;

#[test]
fn deletes_names_items_and_slices() {
    differential::compare(indoc! {r#"
        def key(k: str) -> str:
            print("key", k)
            return k

        def work() -> None:
            xs = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
            del xs[0]
            del xs[-1]
            print(xs)
            del xs[1:3]
            print(xs)
            del xs[::2]
            print(xs)
            del xs[::-1]
            print(xs)
            d = {"a": 1, "b": 2, "c": 3}
            del d[key("b")]
            d["b"] = 4
            print(d)
            y = 1
            z = [1, 2]
            del y, z[0]
            print(z)
            y = "again"
            print(y)
            for i in range(3):
                w = i
                print(w)
                del w
            ys = [1, 2, 3, 4, 5, 6]
            del ys[5:1], ys[100:]
            print(ys)
            del ys[-2::-2]
            print(ys)
            a = 1
            b = 2
            ys[0] = 3
            del [a, (b, ys[0])]
            print(ys)
            zs = [1, 2, 3, 4, 5]
            i = 0
            while i < len(zs):
                del zs[i]
                i += 1
            print(zs)
            nested = {"a": [1, 2, 3], "b": [4]}
            del nested["a"][0], nested["a"][True:]
            print(nested)
            grid = [[1, 2, 3], [4, 5, 6]]
            del grid[1][False:True], grid[0][-1]
            print(grid)
            n: int | None = None
            del zs[True], zs[n:]
            print(zs)

        def f() -> int:
            return 1

        def shadow() -> None:
            f = 2
            del f

        work()
        shadow()
    "#});
}

#[test]
fn deleted_globals_raise_name_error() {
    differential::compare_error(indoc! {"
        total = 10

        def read_total() -> int:
            return total

        print(read_total())
        del total
        total = 3
        print(read_total())
        del total
        print(read_total())
    "});
}

#[test]
fn deleted_globals_read_by_a_try_clause_raise_name_error() {
    differential::compare(indoc! {r#"
        total = 10


        def drop_total() -> None:
            global total
            del total


        drop_total()
        try:
            print(total)
        except NameError:
            print("gone")
        total = 3
        try:
            drop_total()
            del total
        except NameError:
            print("gone")
        print("end")
    "#});
}

#[test]
fn rebound_globals_that_no_function_deletes_stay_readable_in_a_try_clause() {
    differential::compare(indoc! {"
        total = 1


        def bump() -> None:
            global total
            total = 2


        bump()
        try:
            seen = total
        except NameError:
            seen = 0
        print(seen)
    "});
}

#[test]
fn clauses_that_a_deleted_global_cannot_reach_stay_accepted() {
    differential::compare(indoc! {r#"
        total = 10


        def drop_total() -> None:
            global total
            del total


        def set_total(value: int) -> None:
            global total
            total = value


        set_total(3)
        try:
            total = 4
        except NameError:
            print("unbound")
        try:
            seen = total
        except ValueError:
            seen = 0
        print(total, seen)
    "#});
    differential::compare(indoc! {r#"
        total = 10


        def drop_total() -> None:
            global total
            del total


        try:
            read = lambda: total
        except NameError:
            print("unbound")
        print(read())
    "#});
}

#[test]
fn rejects_clauses_that_a_deleted_global_reaches() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        total = 10


        def drop_total() -> None:
            global total
            del total


        drop_total()
        try:
            del total
        except NameError:
            print("gone")
        print("end")
    "#}), @"
    input.py:12:1: error[unsupported-syntax] `except` clause that ty reports as unreachable is not supported yet
    ");
}

#[test]
fn loops_delete_and_rebind_names() {
    differential::compare(indoc! {"
        def rebound() -> None:
            x = 1
            while x < 3:
                x += 1
                del x
                x = 5
            print(x)

        def branches(n: int) -> None:
            y = 0
            for i in range(n):
                del y
                if i % 2:
                    y = i
                    continue
                y = -i
            print(y)

        def broken(c: bool) -> None:
            z = 1
            for i in range(3):
                del z
                if c:
                    break
                z = i
            w = 2
            for i in range(2):
                del w
                if i == 1:
                    w = 3
                    break
                w = 4
            print(w)

        def nested() -> None:
            v = 0
            for i in range(2):
                for j in range(2):
                    del v
                    v = i + j
                print(v)
            print(v)

        def returns(c: bool) -> None:
            x = 1
            for i in range(3):
                del x
                if c:
                    return
                x = i
            print(x)

        def inner_break() -> None:
            t = 0
            for i in range(2):
                for j in range(2):
                    del t
                    t = i + j
                    break
                print(t)

        rebound()
        branches(3)
        returns(False)
        returns(True)
        inner_break()
        broken(False)
        nested()
    "});
}

#[test]
fn deletion_errors() {
    differential::compare_errors(&[
        "xs = [1, 2]\ndel xs[2]\n",
        "xs = [1, 2]\ndel xs[-3]\n",
        "d = {'a': 1}\ndel d['b']\n",
    ]);
}

#[test]
fn rejects_slice_deletion_from_dicts() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        d: dict[slice, int] = {}
        del d[1:2]
    "}), @"input.py:2:5: error[unsupported-operation] deleting a slice of `dict[slice[Any, Any, Any], int]` is not supported");
}

#[test]
fn rejects_reads_of_deleted_names() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return 1

        def read(c: bool) -> None:
            x = 1
            if c:
                del x
            print(x)

        def unbound(c: bool) -> None:
            if c:
                y = 1
            del y

        def unbound_at_continue(c: bool) -> None:
            x = 1
            while x < 3:
                del x
                if c:
                    continue
                x = 5

        def unbound_after_break(c: bool) -> None:
            z = 1
            for i in range(3):
                del z
                if c:
                    break
                z = i
            print(z)

        def unbound_after_nested_loop() -> None:
            v = 0
            for i in range(2):
                for j in range(i):
                    v = j
                    del v
            print(v)

        def chain(n: int) -> None:
            u = 0
            for i in range(n):
                del u
                if i == 0:
                    u = 1
                elif i == 1:
                    u = 2
            print(u)

        def deleted_before_inner_break(c: bool) -> None:
            t = 0
            for i in range(2):
                for j in range(2):
                    del t
                    if c:
                        break
                    t = j
                print(t)

        del f
    "}), @"
    input.py:8:11: error[possibly-unbound] reading `x` before every path assigns it is not supported
    input.py:13:9: error[possibly-unbound] deleting `y` before every path assigns it is not supported
    input.py:17:11: error[possibly-unbound] reading `x` before every path assigns it is not supported
    input.py:30:11: error[possibly-unbound] reading `z` before every path assigns it is not supported
    input.py:38:11: error[possibly-unbound] reading `v` before every path assigns it is not supported
    input.py:43:13: error[possibly-unbound] deleting `u` before every path assigns it is not supported
    input.py:48:11: error[possibly-unbound] reading `u` before every path assigns it is not supported
    input.py:54:17: error[possibly-unbound] deleting `t` before every path assigns it is not supported
    input.py:58:15: error[possibly-unbound] reading `t` before every path assigns it is not supported
    input.py:60:5: error[unsupported-syntax] deleting the function, import, type variable or type alias `f` is not supported
    ");
}

// A loop may replace values, and may change the keys if it stops before the
// next step. Native code raises after any change to the keys, so only
// changes of size compare with CPython; dict/tests.rs pins the rest.
#[test]
fn changes_while_iterating() {
    differential::compare(indoc! {"
        d: dict[int, int] = {0: 0, 1: 1, 2: 2}
        for k in d:
            d[k] = k * 10
        for k, v in d.items():
            d[k] = v + 1
        print(d)
        for k in d:
            del d[k]
            d[k + 100] = k
            break
        for v in d.values():
            d[-1] = v
            break
        print(d)
    "});
    let views = ["d", "d.keys()", "d.values()", "d.items()"]
        .map(|view| (view, "d[k + 100] = k", 3))
        .into_iter()
        .chain([("d", "del d[k]", 1), ("d", "del d[k]", 3)]);
    let cases: Vec<String> = views
        .map(|(view, change, step)| {
            formatdoc! {"
                d: dict[int, int] = {{0: 0, 1: 1, 2: 2}}
                n = 0
                for item in {view}:
                    print(item)
                    n += 1
                    k = n - 1
                    if n == {step}:
                        {change}
            "}
        })
        .collect();
    differential::compare_errors(&cases);
}

#[test]
fn deletion_in_loop_else() {
    differential::compare(indoc! {"
        def f(xs: list[int]) -> None:
            data = [0]
            for x in xs:
                if x > 1:
                    break
            else:
                del data
                print('deleted')
                return
            data.append(x)
            print(data)

        f([1])
        f([1, 2])
    "});
}
