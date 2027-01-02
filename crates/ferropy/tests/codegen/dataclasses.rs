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
fn generic_dataclasses_inherit() {
    differential::compare(indoc! {r#"
        from dataclasses import InitVar, dataclass, field
        from typing import Generic, TypeVar

        T = TypeVar("T")


        def make() -> int:
            return 4


        @dataclass(order=True)
        class Box(Generic[T]):
            x: T
            n: int = field(default_factory=make)


        @dataclass(order=True)
        class Named(Box[T]):
            name: str = "a"


        @dataclass
        class Ints(Box[int]):
            extra: InitVar[int] = 3

            def __post_init__(self, extra: int) -> None:
                self.x += extra


        class Words(Named[str]):
            pass


        @dataclass(frozen=True)
        class Cell(Generic[T]):
            x: T


        @dataclass(frozen=True)
        class Pair(Cell[T]):
            y: T


        print(Box(1), Box("a", 2), Box(1) == Box(1), Box(1) < Box(2))
        print(Named("x"), Named(1.5, name="q"), Named(1) < Named(2), Named(1) == Named(1))
        print(Ints(1), Ints(1, extra=5), Ints(1) == Box(4))
        print(Words("w"), Words("w") == Words("w"), Words("w") < Words("z"))
        print(Cell(1), Pair("a", "b"), hash(Pair(1, 2)) == hash(Pair(1, 2)), Pair(1, 2) == Pair(1, 3))
        b: Box[int] = Ints(2)
        print(b.x + 1, b.n)
    "#});
}

// Each class inherits from every class before it.
#[test]
fn deep_inheritance() {
    for decorator in ["", "@dataclass\n"] {
        let mut source = "from dataclasses import dataclass\n".to_owned();
        for index in 0..40 {
            let base = match index {
                0 => String::new(),
                _ => format!("(C{})", index - 1),
            };
            write!(
                source,
                "\n\n{decorator}class C{index}{base}:\n    x{index}: int = {index}\n"
            )
            .unwrap();
        }
        source += "\n\nprint(C39().x0, C39().x39, C20().x20)\n";
        if !decorator.is_empty() {
            source += "print(C39(5), C39() == C39(), C20())\n";
        }
        differential::compare(source.as_str());
    }
}

// Each pair of classes has the same base, and the next class has both.
#[test]
fn repeated_diamonds() {
    let mut source = "class C0:\n    x: int = 0\n".to_owned();
    for index in 1..=25 {
        let base = index - 1;
        write!(
            source,
            "\n\nclass L{index}(C{base}):\n    pass\n\n\nclass R{index}(C{base}):\n    \
             x = {index}\n\n\nclass C{index}(L{index}, R{index}):\n    pass\n"
        )
        .unwrap();
    }
    source += "\n\nprint(C25().x, C1().x)\n";
    differential::compare(source.as_str());
}

#[test]
fn exhaustive_inheritance() {
    differential::compare(Program::fixture("exhaustive", "dataclass_inheritance.py"));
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
fn an_init_var_has_an_unhashable_default() {
    differential::compare(indoc! {r"
        from dataclasses import InitVar, dataclass


        @dataclass
        class Item:
            size: int
            seen: InitVar[list[int]] = []

            def __post_init__(self, seen: list[int]) -> None:
                seen.append(self.size)
                self.size = len(seen)


        @dataclass
        class Derived(Item):
            name: str = 'derived'


        print(Item(5), Derived(6), Item(7, [1, 2, 3]), Derived(8))
    "});
}

#[test]
fn factories_of_fields_that_are_no_parameters_run_in_order() {
    differential::compare(indoc! {r#"
        from dataclasses import dataclass, field


        def first() -> int:
            print("first")
            return 1


        def second() -> int:
            print("second")
            return 2


        @dataclass
        class Item:
            a: int = field(default_factory=first, init=False, kw_only=True)
            b: int = field(default_factory=second, init=False)


        @dataclass
        class Derived(Item):
            c: int = field(default_factory=first, init=False, kw_only=True)
            d: int = field(default_factory=second, init=False)


        print(Item())
        print(Derived())
    "#});
}

#[test]
fn inherited_fields_choose_what_the_hash_reads() {
    differential::compare(indoc! {r#"
        from dataclasses import dataclass, field


        class Key:
            def __init__(self, name: str) -> None:
                self.name = name

            def __eq__(self, other: object) -> bool:
                return isinstance(other, Key)

            def __hash__(self) -> int:
                print("hash", self.name)
                return 1


        @dataclass(unsafe_hash=True)
        class Base:
            both: Key
            hashed: Key = field(compare=False, hash=True)
            compared: Key = field(hash=False)
            neither: Key = field(compare=False)


        @dataclass(unsafe_hash=True)
        class Derived(Base):
            own: Key


        class Plain(Base):
            pass


        keys = [Key("both"), Key("hashed"), Key("compared"), Key("neither"), Key("own")]
        hash(Base(keys[0], keys[1], keys[2], keys[3]))
        hash(Derived(keys[0], keys[1], keys[2], keys[3], keys[4]))
        hash(Plain(keys[0], keys[1], keys[2], keys[3]))
    "#});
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

// What a class in a generated program of base classes declares for a field.
#[derive(Clone, Copy, PartialEq)]
enum Declared {
    Required,
    Value,
    Factory,
    InitVar,
    Hidden,
    Made,
}

impl Declared {
    const ALL: [Self; 6] = [
        Self::Required,
        Self::Value,
        Self::Factory,
        Self::InitVar,
        Self::Hidden,
        Self::Made,
    ];

    fn initialized(self) -> bool {
        !matches!(self, Self::Hidden | Self::Made)
    }

    fn required(self) -> bool {
        matches!(self, Self::Required | Self::InitVar)
    }

    fn source(self, name: &str, value: usize) -> String {
        match self {
            Self::Required => format!("{name}: int"),
            Self::Value => format!("{name}: int = {value}"),
            Self::Factory => format!("{name}: int = field(default_factory=make)"),
            Self::InitVar => format!("{name}: InitVar[int]"),
            Self::Hidden => format!("{name}: int = field(init=False, default={value})"),
            Self::Made => format!("{name}: int = field(init=False, default_factory=make)"),
        }
    }
}

type Declarations = Vec<(&'static str, Declared)>;

// Every way to declare none, one or both of `names`, by the number declared.
fn declarations(names: [&'static str; 2]) -> [Vec<Declarations>; 3] {
    let one = |name| Declared::ALL.map(|kind| vec![(name, kind)]);
    let both = Declared::ALL
        .iter()
        .flat_map(|&a| Declared::ALL.map(|b| vec![(names[0], a), (names[1], b)]));
    [vec![Vec::new()], names.map(one).concat(), both.collect()]
}

// The fields of a class that declares `own` and inherits `base`. `None` when Python
// or the strict gate rejects the class.
fn inherited(base: &Declarations, own: &Declarations) -> Option<Declarations> {
    let mut fields = base.clone();
    for &(name, kind) in own {
        let Some(known) = fields.iter_mut().find(|known| known.0 == name) else {
            fields.push((name, kind));
            continue;
        };
        let bound = matches!(known.1, Declared::Value | Declared::Hidden);
        let mixed = (known.1 == Declared::InitVar) != (kind == Declared::InitVar);
        if bound && kind.required() || mixed {
            return None;
        }
        known.1 = kind;
    }
    let parameters = fields.iter().filter(|field| field.1.initialized());
    let called = fields
        .iter()
        .filter(|field| matches!(field.1, Declared::Factory | Declared::Made));
    (parameters.is_sorted_by_key(|field| !field.1.required())
        && called.is_sorted_by_key(|field| !field.1.initialized()))
    .then_some(fields)
}

// A dataclass with the declarations `own`, whose fields with those that it
// inherits are `fields`.
fn declared(name: &str, base: &str, own: &Declarations, fields: &Declarations) -> String {
    let mut class = format!("@dataclass(order=True)\nclass {name}{base}:\n    \"\"\"Doc.\"\"\"\n");
    for (index, (name, kind)) in own.iter().enumerate() {
        writeln!(class, "    {}", kind.source(name, 20 + index)).unwrap();
    }
    let (mut parameters, mut values) = (String::new(), String::new());
    for (name, _) in fields.iter().filter(|field| field.1 == Declared::InitVar) {
        write!(parameters, ", {name}: int").unwrap();
        write!(values, ", {name}").unwrap();
    }
    write!(
        class,
        "\n    def __post_init__(self{parameters}) -> None:\n        print(\"{name}\"{values})\n\n\n"
    )
    .unwrap();
    class
}

// Calls that give a class with `fields` each number of arguments that it takes.
fn constructed(name: &str, fields: &Declarations) -> String {
    let parameters = fields.iter().filter(|field| field.1.initialized());
    let required = parameters
        .clone()
        .filter(|field| field.1.required())
        .count();
    let mut body = format!("\n\ndef show_{name}() -> None:\n");
    for given in required..=parameters.count() {
        let values: Vec<_> = (1..=given).map(|value| value.to_string()).collect();
        writeln!(body, "    show({name}({}))", values.join(", ")).unwrap();
    }
    write!(body, "\n\nshow_{name}()\n").unwrap();
    body
}

// Modules that each have one of `bases` and some of the classes `deriveds`.
fn inheriting(bases: &[Declarations], deriveds: &[Declarations]) -> Vec<String> {
    let mut modules = Vec::new();
    for base in bases {
        let Some(fields) = inherited(&Vec::new(), base) else {
            continue;
        };
        let classes: Vec<_> = deriveds
            .iter()
            .filter_map(|own| Some((own, inherited(base, own)?)))
            .collect();
        for classes in classes.chunks(10) {
            let mut module = format!(
                "from dataclasses import InitVar, dataclass, field\n\nfrom values import make\n\n\n{}\
                 def show(a: Base) -> None:\n    print(a, a == first, first == a, a == a)\n    \
                 try:\n        print(a < first, a >= first)\n    except TypeError:\n        \
                 print(\"TypeError\")\n\n\nfirst = Base({})\n",
                declared("Base", "", base, &fields),
                fields
                    .iter()
                    .filter(|field| field.1.required())
                    .map(|_| "1")
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            module += &constructed("Base", &fields);
            for (index, (own, fields)) in classes.iter().enumerate() {
                let name = format!("D{index}");
                module += "\n\n";
                module += declared(&name, "(Base)", own, fields).trim_end();
                module += "\n";
                module += &constructed(&name, fields);
                // A class without a decorator keeps the methods of its base.
                if index % 4 == 0 {
                    write!(module, "\n\nclass P{index}({name}):\n    pass\n").unwrap();
                    module += &constructed(&format!("P{index}"), fields);
                }
            }
            modules.push(module);
        }
    }
    modules
}

fn compare_inheriting(modules: &[String]) {
    let make = "def make() -> int:\n    print(\"make\")\n    return 10\n";
    for modules in modules.chunks(8) {
        let mut entry = String::new();
        let mut files = vec![("values.py".to_owned(), make.to_owned())];
        for (index, module) in modules.iter().enumerate() {
            writeln!(entry, "import part{index}").unwrap();
            files.push((format!("part{index}.py"), module.clone()));
        }
        files.insert(0, ("input.py".to_owned(), entry));
        let files: Vec<_> = files
            .iter()
            .map(|(path, source)| (path.as_str(), source.as_str()))
            .collect();
        differential::compare(files.as_slice());
    }
}

#[test]
fn exhaustive_derived_classes() {
    let [none, one, _] = declarations(["a", "b"]);
    let bases = [none, one[..Declared::ALL.len()].to_vec()].concat();
    compare_inheriting(&inheriting(&bases, &declarations(["a", "c"]).concat()));
}

#[test]
fn exhaustive_base_classes() {
    let [_, _, bases] = declarations(["a", "b"]);
    let [none, one, _] = declarations(["a", "c"]);
    compare_inheriting(&inheriting(&bases, &[none, one].concat()));
}

// A base class and its defaults come from another module, in a program that is
// emitted once.
#[test]
fn exhaustive_inheritance_in_small_programs() {
    for kind in Declared::ALL {
        let base = vec![("a", kind)];
        let fields = inherited(&Vec::new(), &base).unwrap();
        let class = declared("Base", "", &base, &fields);
        let argument = if kind.required() { "1" } else { "" };
        for derived in [
            "@dataclass\nclass Item(Base):\n    \"\"\"Doc.\"\"\"\n",
            "class Item(Base):\n    pass\n",
        ] {
            let entry = format!(
                "from dataclasses import dataclass\n\nfrom base import Base\n\n\n{derived}\n\n\
                 print(Item({argument}))\n"
            );
            let base = format!(
                "from dataclasses import InitVar, dataclass, field\n\n\n\
                 def make() -> int:\n    return 10\n\n\n{class}"
            );
            differential::compare([("input.py", entry.as_str()), ("base.py", base.as_str())]);
        }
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

#[test]
fn dataclass_inheritance_with_descriptors() {
    differential::compare(indoc! {r"
        from dataclasses import dataclass, field


        class Ten:
            def __get__(self, instance: object, owner: type | None = None) -> int:
                return 10


        class Plain:
            ten = Ten()


        @dataclass
        class Base(Plain):
            a: int = 1


        @dataclass
        class Derived(Base):
            other = Ten()
            b: list[int] = field(default_factory=list)


        item = Derived(3, [4])
        print(Base(2), item, Derived(), item == Derived(3, [4]), item == Base(3))
        print(item.ten, item.other)
    "});
}

#[test]
fn mixins_forward_arguments_to_generated_init() {
    differential::compare(indoc! {r#"
        from dataclasses import InitVar, dataclass, field


        class Tagged:
            def __init__(self, tag: str, *args: object, **kwargs: object) -> None:
                super().__init__(*args, **kwargs)
                self.tag = tag


        @dataclass
        class Point:
            a: int
            b: str = "b"
            c: list[int] = field(default_factory=list)
            scale: InitVar[int] = 2

            def __post_init__(self, scale: int) -> None:
                self.a *= scale


        class Item(Tagged, Point):
            pass


        first = Item("t", 1)
        second = Item("u", 1, b="q", c=[3], scale=5)
        print(first.tag, first, first.c, second.tag, second)
        print(first == Item("other", 1), first == second)
        try:
            Item("t")
        except TypeError:
            print("missing")
        try:
            Item("t", 1, nope=3)
        except TypeError:
            print("unexpected")
    "#});
}
