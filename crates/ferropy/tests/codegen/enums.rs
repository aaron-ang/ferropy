use std::fmt::Write;

use crate::differential;
use crate::support::Program;

#[test]
fn exhaustive_lookups() {
    differential::compare(Program::fixture("exhaustive", "enums.py"));
}

// Values, no two of which are equal, and `auto()`.
const VALUES: [&str; 6] = ["1", "0.5", "'a'", "(1, 'b')", "None", "auto()"];

// The values of the members of every enum with one or two members that strict
// mode accepts. `auto()` follows only itself, and ty takes a member with the
// value of an earlier one for its alias only if the value is an `int` or a `str`.
fn enums() -> Vec<Vec<&'static str>> {
    let mut found: Vec<Vec<&str>> = vec![Vec::new()];
    let mut start = 0;
    for _ in 0..2 {
        let end = found.len();
        for index in start..end {
            for value in VALUES {
                let first = &found[index];
                let accepted = match value {
                    "auto()" => first.iter().all(|&other| other == value),
                    "1" | "'a'" => true,
                    _ => !first.contains(&value),
                };
                if accepted {
                    let mut values = first.clone();
                    values.push(value);
                    found.push(values);
                }
            }
        }
        start = end;
    }
    found.split_off(1)
}

fn definition(name: &str, values: &[&str]) -> String {
    let mut class = format!("class {name}(Enum):\n");
    for (name, value) in ["A", "B", "C"].iter().zip(values) {
        writeln!(class, "    {name} = {value}").unwrap();
    }
    class
}

// Another module than the one that uses an enum defines it.
#[test]
fn exhaustive_members_in_modules() {
    let mut entry = String::new();
    let mut modules = Vec::new();
    for (part, enums) in enums().chunks(10).enumerate() {
        let mut module = String::from("from enum import Enum, auto\n");
        writeln!(entry, "import part{part}").unwrap();
        for (index, values) in enums.iter().enumerate() {
            let name = format!("E{index}");
            write!(module, "\n\n{}", definition(&name, values)).unwrap();
            let name = format!("part{part}.{name}");
            write!(
                entry,
                "\n\ndef show{part}_{index}() -> None:\n    \
                 print(list({name}), len({name}))\n    \
                 for value in [1, 1.0, True, 0.5, 'a', (1, 'b'), None, 2, *{name}]:\n        \
                 try:\n            print({name}(value), end=' ')\n        \
                 except ValueError as error:\n            print(error, end=' ')\n"
            )
            .unwrap();
            for member in ["A", "B"].iter().take(values.len()) {
                writeln!(
                    entry,
                    "    print({name}.{member}, {name}['{member}'].name, {name}.{member}.value)"
                )
                .unwrap();
            }
            writeln!(entry, "\n\nshow{part}_{index}()").unwrap();
        }
        modules.push((format!("part{part}.py"), module));
    }
    modules.insert(0, ("input.py".to_owned(), entry));
    let modules: Vec<_> = modules
        .iter()
        .map(|(path, source)| (path.as_str(), source.as_str()))
        .collect();
    differential::compare(modules.as_slice());
}

// One small program for each use of an enum. A program that has more in it is
// often emitted twice, which can hide a name that nothing stores.
#[test]
fn exhaustive_uses_in_small_programs() {
    let uses = [
        "print(E)",
        "print(E.A)",
        "print(repr(E.B))",
        "print(E.A.name)",
        "print(E.B.value)",
        "print(E('a'))",
        "print(E['B'])",
        "print(E['C'])",
        "print(len(E))",
        "print(list(E))",
        "print([member.value for member in E])",
        "print(E.A in E)",
        "print(list(reversed(E)))",
        "for member in E:\n    print(member)",
        "first, second = E\nprint(second)",
        "def name(member: E) -> str:\n    match member:\n        case E.C:\n            return 'first'\n        case E.B:\n            return 'second'\n\n\nprint(name(E.A), name(E.B))",
        "print(*E)",
        "print(f'{E.A:>8}')",
        "kind = E\nprint(kind.A, kind('a'), kind['A'], len(kind), list(kind))",
        "def show(kind: type[E]) -> None:\n    print(kind.A, kind(1), kind['A'], [*kind])\n\n\nshow(E)",
        "from collections.abc import Callable\n\n\ndef show(call: Callable[..., E]) -> None:\n    print(call(1))\n    try:\n        call()\n    except TypeError:\n        print('TypeError')\n\n\nshow(E)",
        // A lambda and the name of a function cannot hold the enum.
        "from collections.abc import Callable\n\n\ndef add(a: int, b: int) -> int:\n    return a + b\n\n\ndef apply(call: Callable[[int, int], int]) -> int:\n    return call(1, 2)\n\n\nheld: object = E\npair = (1, 2)\nprint(held, add(*pair), apply(add), apply(lambda a, b: a * b))",
        "def show() -> None:\n    print(E.C, [*E], E(1))\n\n\nshow()",
    ];
    for shown in uses {
        differential::compare(&format!(
            "from enum import Enum\n\n\n{}\n\n{shown}\n",
            definition("E", &["1", "'a'", "1"])
        ));
    }
}
