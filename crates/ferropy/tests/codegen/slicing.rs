use indoc::indoc;

use crate::{differential, support::Program};

#[test]
fn slices() {
    differential::compare(indoc! {r#"
        def f(n: int) -> int:
            print("f", n)
            return n

        xs = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
        print(xs[2:5], xs[:3], xs[7:], xs[:], xs[-3:], xs[:-7], xs[-100:100])
        print(xs[::2], xs[1::3], xs[::-1], xs[::-3], xs[8:2:-2], xs[2:8:-1], xs[-1:-4:-1])
        print(xs[5:2], xs[100:], xs[:-100], xs[-2::-4], xs[f(1):f(3)])
        t = (1, "a", 2.5, None)
        print(t[1:], t[::-1], t[1:3], t[:0], t[:], t[-1:][0])
        s = "héllo wörld"
        print(s[1:4], s[::-1], s[-5:], s[::3], s[100:], s[:-100], s[-3:-1])
        big = 100000000000000000000
        print(xs[-big:big], xs[big:], xs[::big], xs[::-big], s[::-big])
        i: int | None = None
        j = 3
        print(xs[i:j], xs[True:], xs[j:i], len(xs[::2]))
        copy = xs[:]
        copy[0] = 100
        print(xs[0], copy[0])
        for x in xs[::-4]:
            print(x)
    "#});
}

#[test]
fn slice_assignment() {
    differential::compare(indoc! {r#"
        def f(n: int) -> int:
            print("f", n)
            return n

        def g() -> list[int | str]:
            print("g")
            return [7, 8]

        ys: list[int | str] = [1, 2, 3, 4, 5]
        ys[1:3] = [20, 30, 40]
        print(ys)
        ys[:0] = (7, 8)
        print(ys)
        ys[len(ys):] = "ab"
        print(ys)
        ys[::2] = [0, 0, 0, 0, 0]
        print(ys)
        ys[5:1] = [9]
        print(ys)
        ys[:] = ys
        print(ys)
        ys[f(0):f(1)] = g()
        print(ys)
        ys[f(0):f(4):f(2)] = g()
        print(ys)
        zs: list[int | str] = [1, 2, 3]
        zs[1:2] = []
        print(zs)
        zs[::-1] = [5, 6]
        print(zs)
        zs[::-1] = zs
        print(zs)
        zs[0:0] = {"k": 1, "m": 2}
        print(zs)
        a, zs[1:] = 1, [2]
        print(a, zs)
    "#});
}

#[test]
fn slice_errors() {
    // ty rejects a literal zero step, so a call hides it.
    differential::compare_errors_with_prelude(
        indoc! {"
            def zero() -> int:
                return 0
        "},
        &[
            "print([1, 2][::zero()])",
            "print((1, 2)[1::zero()])",
            "print('ab'[::zero()])",
            indoc! {"
                xs = [1, 2]
                xs[::zero()] = [1]
            "},
            indoc! {"
                xs = [1, 2, 3]
                xs[::2] = [1]
            "},
            indoc! {"
                xs = [1, 2, 3]
                xs[::-1] = [1, 2, 3, 4]
            "},
        ],
    );
}

#[test]
fn rejects_slice_assignment_to_dicts() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        d: dict[slice, list[int]] = {}
        d[1:2] = [3]
        d[1:2] += [3]
    "}), @"
    input.py:2:1: error[unsupported-operation] assigning to a slice of `dict[slice[Any, Any, Any], list[int]]` is not supported
    input.py:3:1: error[unsupported-operation] assigning to a slice of `dict[slice[Any, Any, Any], list[int]]` is not supported
    ");
}

#[test]
fn augmented_slice_assignment() {
    differential::compare(indoc! {r#"
        def f(n: int) -> int:
            print("f", n)
            return n

        def g(xs: list[int]) -> list[int]:
            print("g", xs)
            xs.append(9)
            return [7, 8]

        xs = [1, 2, 3, 4]
        xs[1:3] += [5, 6]
        print(xs)
        xs[:0] += []
        print(xs)
        xs[f(0):f(2)] += g(xs)
        print(xs)
        xs[::2] += []
        print(xs)
        xs[:2] += xs
        print(xs)
        xs[-1:] += (0, 0)
        print(xs)
        ys: list[int | str] = [1, "a"]
        ys[len(ys):] += ["b", 2]
        print(ys)
        alias = xs
        xs[1:3] *= 2
        print(xs, alias)
        xs[::2] *= 1
        xs[:2] *= 0
        print(xs)
        xs[f(0):f(1)] *= f(3)
        print(xs)
        xs[-1:] *= True
        print(xs)
    "#});
}

#[test]
fn augmented_slice_assignment_errors() {
    differential::compare_errors(&[
        indoc! {"
            xs = [1, 2, 3]
            xs[::2] += [4]
        "},
        indoc! {"
            xs = [1, 2, 3]
            xs[::2] *= 2
        "},
    ]);
}

#[test]
fn every_index_and_slice_of_short_sequences() {
    differential::compare(Program::fixture("exhaustive", "sequences.py"));
}
