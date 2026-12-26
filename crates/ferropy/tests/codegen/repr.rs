//! Container formatting: deep nesting natively, and other cases against
//! each supported `CPython` release.

use indoc::indoc;

use super::{differential, native};
use crate::support::{self, Program};

support::per_release!(default: deep_nesting_has_no_limit);

// CPython raises RecursionError or exhausts its stack at this depth. Native
// code has no nesting limit, so this program does not compare with CPython.
fn deep_nesting_has_no_limit(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(indoc! {"
        def nest(depth: int) -> None:
            x: list[object] = []
            y: list[object] = []
            t: tuple[object, ...] = ()
            u: tuple[object, ...] = ()
            d: dict[int, object] = {}
            for _ in range(depth):
                x = [x]
                y = [y]
                t = (t,)
                u = (u,)
                d = {0: d}
            print(len(repr(x)), len(str(t)), len(f'{d}'))
            print(x == y, t == u, hash(t) == hash(u))
            keyed: dict[tuple[object, ...], int] = {t: 1}
            print(keyed[u])

        nest(200_000)
    "});
    let checked = differential::check(&dir, &program, python);
    assert!(checked.status.success(), "{checked:?}");
    let rust = support::generated_rust(&dir, program.entry());
    let output = native::native(&dir, &rust, python).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        support::text_mode("400002 600002 1000002\nTrue True True\n1\n")
    );
}

#[test]
fn shallow_and_cyclic_containers() {
    differential::compare(indoc! {"
        inner: list[object] = []
        pair = (inner,)
        inner.append(pair)
        print(pair, str(pair), repr(pair), f'{pair!r}')
        print([pair, pair], {'key': pair})
        print(str('word'), repr('word'))
    "});
}

#[test]
fn missing_keys_keep_the_key_error() {
    // CPython's repr of the key may fail at this depth, but the exception
    // is a KeyError either way.
    differential::compare_error(indoc! {"
            def lookup(k: tuple[object, ...]) -> int:
                for _ in range(2_000):
                    k = (k,)
                d: dict[tuple[object, ...], int] = {}
                return d[k]

            print(lookup(()))
        "});

    // An oversized integer fails repr on every supported release.
    differential::compare_error(indoc! {"
        n = 1
        for _ in range(4300):
            n *= 10
        print({1: 2}[n])
    "});
}
