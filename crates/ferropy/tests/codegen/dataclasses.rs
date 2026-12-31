use indoc::indoc;

use crate::differential;

#[test]
fn fields_have_defaults() {
    differential::compare(include_str!("../fixtures/dataclass_defaults.py"));
}

#[test]
fn a_class_changes_what_the_decorator_adds() {
    differential::compare(include_str!("../fixtures/dataclass_options.py"));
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
