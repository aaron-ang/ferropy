use indoc::indoc;
use ruff_python_ast::PythonVersion;

use super::{mixed, modes};

#[test]
fn emits_collections() {
    let source = indoc! {r#"
        LIMIT = 10

        def objects(items: list[str], table: dict[str, int]) -> str:
            parts = []
            index = 0
            for item in items:
                index += 1
                if item in table:
                    continue
                parts.append(f"{index}:{item!r:>6}")
                table[item] = len(parts)
            pair = (items[0], items[-1], items[1:3])
            return ", ".join(parts) + str(pair) + str({1, 2}) + str(0 < len(items) <= LIMIT)

        def unpacks(items: list[str]) -> None:
            for index, item in enumerate(items):
                print(index, item)


        def untyped(x):
            return x
    "#};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(mixed.code);
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.objects: native
    __main__.unpacks: proven, a loop target other than a name
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

#[test]
fn emits_exact_collections() {
    let source = indoc! {"
        def lists(items: list[int], i: int, flag: bool) -> int:
            items.append(i)
            items[i] += 1
            items[i] = items[-1] + items[flag]
            return items[1:2][0]

        def dicts(table: dict[str, int], key: str) -> int | None:
            table[key] = table.get(key, 0) + 1
            table[key] += 1
            return table.get(key)

        # The strict gate rejects this, so the program falls back.
        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(mixed.code);
}
