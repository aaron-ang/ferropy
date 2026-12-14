//! Compare deep container formatting against each supported `CPython` release.

use indoc::{formatdoc, indoc};

use super::{PYTHONS, compare_error, compare_messages, execute};

// Python 3.14 and later include the amount of stack used, which varies by
// platform and build. Check the count and compare all the surrounding text.
fn recursion_message(stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    let line = stderr.lines().last().expect("missing exception");
    assert!(line.starts_with("RecursionError: "), "{stderr}");
    if let Some((prefix, rest)) = line.split_once("(used ") {
        let (size, suffix) = rest.split_once(" kB)").unwrap();
        assert!(size.parse::<usize>().unwrap() > 0);
        format!("{prefix}(used N kB){suffix}")
    } else {
        line.to_owned()
    }
}

#[test]
fn deeply_nested_containers() {
    for (kind, empty, wrap, display) in [
        ("list[object]", "[]", "[x]", "x"),
        ("tuple[object, ...]", "()", "(x,)", "repr(x)"),
        ("dict[int, object]", "{}", "{0: x}", "str(x)"),
    ] {
        let source = formatdoc! {"
            def show(x: {kind}) -> None:
                for _ in range(100_000):
                    x = {wrap}
                print({display})

            show({empty})
        "};
        for version in PYTHONS {
            let (_, python, native) = execute(&source, version);
            assert!(
                !python.status.success() && !native.status.success(),
                "{source} on {version}"
            );
            assert_eq!(native.stdout, python.stdout, "{source} on {version}");
            assert_eq!(
                recursion_message(&native.stderr),
                recursion_message(&python.stderr),
                "{source} on {version}"
            );
        }
    }
}

#[test]
fn shallow_and_cyclic_containers() {
    compare_messages(indoc! {"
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
    // The depth at which the key's repr fails depends on the release and
    // platform, but the original exception must always be a KeyError.
    compare_error(
        indoc! {"
            def lookup(k: tuple[object, ...]) -> int:
                for _ in range(2_000):
                    k = (k,)
                d: dict[tuple[object, ...], int] = {}
                return d[k]

            print(lookup(()))
        "},
        "KeyError",
    );

    // An oversized integer reliably fails repr on every supported release,
    // so compare the fallback message as well.
    compare_messages(indoc! {"
        n = 1
        for _ in range(4300):
            n *= 10
        print({1: 2}[n])
    "});
}
