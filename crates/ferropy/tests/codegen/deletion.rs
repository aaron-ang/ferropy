use indoc::indoc;

use crate::differential::{self, assert_translation};

#[test]
fn deletes_names_items_and_slices() {
    assert_translation!(indoc! {r#"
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
    differential::compare_messages(indoc! {"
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
fn deletion_errors() {
    for program in [
        "xs = [1, 2]\ndel xs[2]\n",
        "xs = [1, 2]\ndel xs[-3]\n",
        "d = {'a': 1}\ndel d['b']\n",
    ] {
        differential::compare_messages(program);
    }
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

        def rebound() -> None:
            x = 1
            while x < 3:
                x += 1
                del x
                x = 5

        del f
    "}), @"
    input.py:8:11: error[possibly-unbound] reading `x` before every path assigns it is not supported
    input.py:13:9: error[possibly-unbound] deleting `y` before every path assigns it is not supported
    input.py:17:11: error[possibly-unbound] reading `x` before every path assigns it is not supported
    input.py:22:5: error[unsupported-syntax] deleting the function or import `f` is not supported
    ");
}
