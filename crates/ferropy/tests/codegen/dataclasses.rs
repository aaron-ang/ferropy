use std::fmt::Write;

use indoc::indoc;

use crate::differential;
use crate::support::{self, Program};

#[test]
fn exhaustive_objects() {
    differential::compare(Program::fixture("exhaustive", "dataclass_objects.py"));
}

#[test]
fn exhaustive_defaults() {
    differential::compare(Program::fixture("exhaustive", "dataclass_constructors.py"));
}

#[test]
fn exhaustive_ordering_and_hashes() {
    differential::compare(Program::fixture("exhaustive", "dataclass_order.py"));
}

#[test]
fn fields_have_defaults() {
    differential::compare(include_str!("../fixtures/dataclass_defaults.py"));
}

#[test]
fn a_class_changes_what_the_decorator_adds() {
    differential::compare(include_str!("../fixtures/dataclass_options.py"));
}

#[test]
fn dataclasses_are_frozen_ordered_and_slotted() {
    differential::compare(include_str!("../fixtures/dataclass_frozen.py"));
}

#[test]
fn fields_hold_values_of_any_type() {
    differential::compare(include_str!("../fixtures/dataclass_values.py"));
}

#[test]
fn a_default_can_hold_an_unhashable_tuple() {
    differential::compare(indoc! {r"
        from dataclasses import dataclass


        def make() -> int | tuple[list[int]]:
            return ([],)


        @dataclass
        class Item:
            value: int | tuple[list[int]] = make()


        print(Item(), Item(3))
    "});
}

#[test]
fn defaults_have_recursive_types() {
    differential::compare_since(
        "3.12",
        indoc! {r"
            from dataclasses import dataclass

            type Nested = int | tuple[Nested, ...]


            def make() -> Nested:
                return (1, (2, 3))


            @dataclass
            class Item:
                value: Nested = make()


            print(Item(), Item(4))
        "},
    );
}

#[test]
fn defaults_are_what_set_name_leaves() {
    differential::compare(indoc! {r#"
        from dataclasses import dataclass


        class D:
            def __set_name__(self, owner: type, name: str) -> None:
                print("set", name)

            def __repr__(self) -> str:
                return "D"


        @dataclass
        class A:
            "The decorator makes no docstring, which would format the default."

            x: int = 3
            d: D = D()
            y: str = "y"


        print(A(), A(4), A(1, y="q"))
        A.x = 9
        print(A(), A.x)


        @dataclass
        class R:
            x: int = 1

            def __init_subclass__(cls) -> None:
                print("no")


        print(R())
    "#});
}

#[test]
fn a_dataclass_comes_from_another_module() {
    differential::compare([
        (
            "input.py",
            indoc! {r#"
                import shapes
                from shapes import Point

                p = Point(1, tags=[1])
                print(p, p.norm(), shapes.Point(2, 3), p == shapes.Point(1, tags=[1]))


                class Sub:
                    p: Point = Point(3)


                print(Sub().p)
                make = Point
                print(make(9, 9, name="z"))


                def f(p: Point) -> str:
                    match p:
                        case Point(1, 5):
                            return "1,5"
                        case Point(x, name="z"):
                            return f"z{x}"
                        case Point(x, y, t):
                            return f"{x} {y} {t}"
                    return "?"


                print(f(p), f(make(9, name="z")), f(Point(8)))
            "#},
        ),
        (
            "shapes.py",
            indoc! {r#"
                from dataclasses import KW_ONLY, dataclass, field


                def fresh() -> list[int]:
                    print("fresh")
                    return [7]


                BASE = 5


                @dataclass
                class Point:
                    x: int
                    y: int = BASE
                    tags: list[int] = field(default_factory=fresh)
                    _: KW_ONLY
                    name: str = "p"

                    def norm(self) -> int:
                        return self.x * self.x + self.y * self.y
            "#},
        ),
    ]);
}

// The arguments come first, then the factories, then what `__post_init__` does.
#[test]
fn a_factory_raises() {
    differential::compare_error(indoc! {r#"
        from dataclasses import dataclass, field


        def fail() -> int:
            print("fail")
            raise KeyError("fail")


        def say(value: int) -> int:
            print(value)
            return value


        @dataclass
        class Item:
            size: int
            weight: int = field(default_factory=fail)
            later: int = field(default_factory=lambda: say(3))

            def __post_init__(self) -> None:
                print("post")


        print(Item(say(1), say(2), say(4)))
        print(Item(say(1)))
    "#});
}

#[derive(Clone, Copy, PartialEq)]
enum Default {
    Required,
    Literal,
    Call,
    Variable,
    Attribute,
    Factory,
}

const COMPUTED: [Default; 3] = [Default::Call, Default::Variable, Default::Attribute];

type Kind = (Default, bool);

const NAMES: [&str; 3] = ["a", "b", "c"];

// Every list of `count` kinds of fields that `dataclass` accepts.
fn kinds(count: usize) -> Vec<Vec<Kind>> {
    let mut found = vec![Vec::new()];
    for _ in 0..count {
        let mut longer = Vec::new();
        for fields in &found {
            for default in [Default::Required, Default::Literal, Default::Factory] {
                for keyword_only in [false, true] {
                    let follows = |&(earlier, keyword_only): &Kind| {
                        earlier != Default::Required && !keyword_only
                    };
                    if default == Default::Required && !keyword_only && fields.iter().any(follows) {
                        continue;
                    }
                    longer.push([fields.as_slice(), &[(default, keyword_only)]].concat());
                }
            }
        }
        found = longer;
    }
    found
}

// Whether the factories of `fields` can run code. The strict gate rejects that
// for a keyword-only field before a positional one.
fn runs_factories(fields: &[Kind]) -> bool {
    let factories = fields.iter().filter(|field| field.0 == Default::Factory);
    factories.is_sorted_by_key(|field| field.1)
}

// Every way to pass values to `fields` in a call, with the keywords in the
// order of the fields and in reverse.
fn calls(fields: &[Kind]) -> Vec<String> {
    let value = |at: usize| {
        if fields[at].0 == Default::Factory && !runs_factories(fields) {
            format!("[say({at})]")
        } else {
            format!("say({at})")
        }
    };
    let positional: Vec<_> = (0..fields.len()).filter(|&at| !fields[at].1).collect();
    let mut found = Vec::new();
    for passed in 0..=positional.len() {
        let (first, rest) = positional.split_at(passed);
        let keywords: Vec<_> = (0..fields.len())
            .filter(|at| rest.contains(at) || fields[*at].1)
            .collect();
        for omitted in 0..1 << keywords.len() {
            let omits = |at: usize| omitted >> at & 1 == 1;
            let valid = |at: usize| !omits(at) || fields[keywords[at]].0 != Default::Required;
            if !(0..keywords.len()).all(valid) {
                continue;
            }
            let mut named: Vec<_> = (0..keywords.len())
                .filter(|&at| !omits(at))
                .map(|at| keywords[at])
                .map(|at| format!("{}={}", NAMES[at], value(at)))
                .collect();
            let arguments: Vec<_> = first.iter().map(|&at| value(at)).collect();
            found.push([arguments.as_slice(), &named].concat().join(", "));
            if named.len() > 1 {
                named.reverse();
                found.push([arguments.as_slice(), &named].concat().join(", "));
            }
        }
    }
    found
}

const VALUES: &str = indoc! {r#"
    LIMIT = 22


    class Limits:
        high = 23


    def say(value: int) -> int:
        print("argument", value)
        return value


    def make_a() -> int:
        print("make a")
        return 10


    def make_b() -> int:
        print("make b")
        return 11


    def make_c() -> int:
        print("make c")
        return 12
"#};

// Where the code that calls a class is.
#[derive(Clone, Copy)]
enum Caller {
    Module,
    Function,
}

// A module with a class for each of `classes`, the kinds of its fields, and
// every valid call of it.
fn constructors(classes: &[Vec<Kind>], caller: Caller) -> String {
    let mut module = String::from(indoc! {"
        from dataclasses import dataclass, field

        from values import LIMIT, Limits, make_a, make_b, make_c, say
    "});
    for (index, fields) in classes.iter().enumerate() {
        write!(module, "\n\n@dataclass\nclass C{index}:\n").unwrap();
        for (name, (default, keyword_only)) in NAMES.iter().zip(fields) {
            let mut options = Vec::new();
            let mut annotation = "int";
            match default {
                Default::Required => {}
                Default::Literal => options.push("default=20".to_owned()),
                Default::Call => options.push("default=say(21)".to_owned()),
                Default::Variable => options.push("default=LIMIT".to_owned()),
                Default::Attribute => options.push("default=Limits.high".to_owned()),
                Default::Factory if !runs_factories(fields) => {
                    options.push("default_factory=list".to_owned());
                    annotation = "list[int]";
                }
                Default::Factory => options.push(format!("default_factory=make_{name}")),
            }
            if *keyword_only {
                options.push("kw_only=True".to_owned());
            }
            let options = options.join(", ");
            writeln!(module, "    {name}: {annotation} = field({options})").unwrap();
        }
        writeln!(module, "\n").unwrap();
        let indent = match caller {
            Caller::Module => "",
            Caller::Function => {
                writeln!(module, "def call{index}() -> None:").unwrap();
                "    "
            }
        };
        for call in calls(fields) {
            writeln!(module, "{indent}print(C{index}({call}))").unwrap();
        }
        if let Caller::Function = caller {
            writeln!(module, "\n\ncall{index}()").unwrap();
        }
    }
    module
}

// Classes with every mix of up to three fields, called in every valid way. Each
// mix has its defaults given by literals and by the other expressions, in turn.
fn mixes() -> Vec<Vec<Kind>> {
    let literals: Vec<_> = (1..=NAMES.len()).flat_map(kinds).collect();
    let mut found = literals.clone();
    for (index, fields) in literals.into_iter().enumerate() {
        let mut computed = fields.clone();
        for (at, field) in computed.iter_mut().enumerate() {
            if field.0 == Default::Literal {
                field.0 = COMPUTED[(index + at) % COMPUTED.len()];
            }
        }
        if computed != fields {
            found.push(computed);
        }
    }
    found
}

fn compare_constructors(caller: Caller) {
    let mut modules = vec![("values.py".to_owned(), VALUES.to_owned())];
    let mut entry = String::new();
    // Unoptimized, the code of one module with every class needs more than the
    // 1 MB of stack that Windows gives the main thread.
    for (index, classes) in mixes().chunks(20).enumerate() {
        writeln!(entry, "import part{index}").unwrap();
        modules.push((format!("part{index}.py"), constructors(classes, caller)));
    }
    modules.insert(0, ("input.py".to_owned(), entry));
    let modules: Vec<_> = modules
        .iter()
        .map(|(path, source)| (path.as_str(), source.as_str()))
        .collect();
    differential::compare(modules.as_slice());
}

#[test]
fn exhaustive_calls_in_modules() {
    compare_constructors(Caller::Module);
}

#[test]
fn exhaustive_calls_in_functions() {
    compare_constructors(Caller::Function);
}

// One small program for each kind of default. A program that has more in it is
// often emitted twice, which can hide a default that nothing stores.
#[test]
fn exhaustive_calls_in_small_programs() {
    let make = "def make() -> int:\n    return 21";
    let limits = "class Limits:\n    high = 23";
    let kinds = [
        ("", "20"),
        (make, "make()"),
        ("LIMIT = 22", "LIMIT"),
        ("LIMIT = 22", "LIMIT + 1"),
        (limits, "Limits.high"),
    ];
    let defaults = kinds
        .into_iter()
        .flat_map(|(setup, value)| {
            [value.to_owned(), format!("field(default={value})")].map(|default| (setup, default))
        })
        .chain([(make, "field(default_factory=make)".to_owned())]);
    for (setup, default) in defaults {
        for show in [
            "print(Item())\n",
            "def show() -> None:\n    print(Item())\n\n\nshow()\n",
        ] {
            differential::compare(&format!(
                "from dataclasses import dataclass, field\n\n{setup}\n\n\n\
                 @dataclass\nclass Item:\n    value: int = {default}\n\n\n{show}"
            ));
        }
    }
}

const OPTIONS: [&str; 5] = ["eq", "order", "unsafe_hash", "frozen", "slots"];

// A class called `name` with the options that the bits of `options` turn on and
// the methods that its body defines, and code that uses it. `None` when Python
// rejects the class.
fn optioned(name: &str, options: usize, eq: bool, hash: bool) -> Option<String> {
    let on = |option: &str| {
        let bit = OPTIONS.iter().position(|&other| other == option).unwrap();
        options >> bit & 1 == 1
    };
    if on("order") && !on("eq") || on("unsafe_hash") && hash {
        return None;
    }
    let arguments = OPTIONS.map(|option| {
        let value = if on(option) { "True" } else { "False" };
        format!("{option}={value}")
    });
    let mut class = format!(
        "@dataclass({})\nclass {name}:\n    a: int\n    b: str = \"b\"\n",
        arguments.join(", ")
    );
    if eq {
        class.push_str(
            "\n    def __eq__(self, other: object) -> bool:\n        return self is other\n",
        );
    }
    if hash {
        class.push_str("\n    def __hash__(self) -> int:\n        return 7\n");
    }
    let ordering = if on("order") {
        "print(x < y, x <= y, x > y, x >= y)"
    } else {
        "pass"
    };
    let change = if on("frozen") {
        "object.__setattr__(items[0], \"a\", 9)"
    } else {
        "items[0].a = 9"
    };
    write!(
        class,
        indoc! {r#"


            def use_{name}() -> None:
                items = [{name}(1), {name}(1), {name}(1, "c"), {name}(2, "a")]
                for x in items:
                    for y in items:
                        print(x == y, x != y)
                        {ordering}
                try:
                    print(hash(items[0]) == hash(items[1]), hash(items[0]) == 7)
                    print({{items[0]: 1, items[1]: 2, items[2]: 3}}[items[0]])
                except TypeError:
                    print("unhashable")
                {change}
                print(items[0].a, items[0].b)


            use_{name}()


        "#},
        name = name,
        ordering = ordering,
        change = change,
    )
    .unwrap();
    Some(class)
}

const IMPORT: &str = "from dataclasses import dataclass\n\n\n";

// Every combination of options and methods, in the entry module and in another.
#[test]
fn exhaustive_options() {
    let mut classes = String::from(IMPORT);
    for options in 0..1 << OPTIONS.len() {
        for (eq, hash) in [(false, false), (false, true), (true, false), (true, true)] {
            let name = format!("C{options}_{}{}", u8::from(eq), u8::from(hash));
            classes.extend(optioned(&name, options, eq, hash));
        }
    }
    differential::compare(&classes);
    differential::compare([
        ("input.py", "import classes\n\nprint(classes.C1_00(1))\n"),
        ("classes.py", classes.as_str()),
    ]);
}

// A program that has one class is emitted once, so nothing hides what the first
// pass leaves out.
#[test]
fn exhaustive_options_in_small_programs() {
    for options in [
        0b00001, 0b00000, 0b00011, 0b00101, 0b01001, 0b10001, 0b11111,
    ] {
        let class = optioned("Item", options, false, false).expect("Python takes the options");
        differential::compare(&format!("{IMPORT}{class}"));
    }
}

// Python 3.14 defers annotations, but `dataclass` evaluates those of its fields.
#[test]
fn dataclass_annotations_that_run_code() {
    let source = indoc! {r"
        from dataclasses import dataclass, field
        from typing import Annotated


        def mark() -> int:
            print('mark')
            return 1


        @dataclass
        class Item:
            a: Annotated[list[int], mark()] = field(default_factory=list)


        class Plain:
            a: Annotated[int, mark()] = 1


        print(Item(), Plain().a)
    "};
    let arguments = ["--output-format", "concise", "--python-version", "3.14"];
    insta::assert_snapshot!(support::errors(&support::rejection(source, &arguments)), @"
    input.py:12:8: error[unsupported-syntax] `Annotated` metadata other than literals is not supported
    ");
    let postponed = format!("from __future__ import annotations\n{source}");
    differential::compare(&postponed);
}
