use indoc::indoc;

use crate::differential;

#[test]
fn a_class_statement_calls_the_init_subclass_of_its_parent() {
    differential::compare(include_str!("../fixtures/init_subclass.py"));
}

#[test]
fn a_class_statement_calls_the_set_name_of_the_values_it_binds() {
    differential::compare(include_str!("../fixtures/set_name.py"));
}

#[test]
fn hooks_come_from_another_module() {
    differential::compare([
        (
            "input.py",
            indoc! {r#"
            import plugins
            from plugins import Base, Named


            class One(Base, order=1):
                tag = Named()

                def hello(self) -> str:
                    return "one"


            class Two(plugins.Base):
                pass


            print(One.tag.label, [kind().hello() for kind in Base.known])
        "#},
        ),
        (
            "plugins.py",
            indoc! {r#"
                class Named:
                    label = ""

                    def __set_name__(self, owner: type, name: str) -> None:
                        self.label = f"{owner.__name__}.{name}"


                class Base:
                    known: list[type["Base"]] = []

                    def __init_subclass__(cls, *, order: int = 0) -> None:
                        super().__init_subclass__()
                        cls.known.append(cls)
                        print("register", cls.__name__, order)

                    def hello(self) -> str:
                        return "base"
            "#},
        ),
    ]);
}

#[test]
fn a_hook_that_raises_ends_the_class_statement() {
    differential::compare_error(indoc! {r#"
        class Loose:
            def __init_subclass__(cls, **kwargs: object) -> None:
                print("init", cls.__name__)
                super().__init_subclass__(**kwargs)


        class Fine(Loose):
            pass


        class Bad(Loose, size=3):
            pass


        print("not reached")
    "#});
    // Python wrapped the exception of `__set_name__` before 3.12.
    differential::compare([
        (
            "input.py",
            indoc! {"
            def load() -> None:
                import failing

                print(failing.VALUE)


            try:
                load()
            except Exception as error:
                print(type(error).__name__, repr(error.__cause__))
        "},
        ),
        (
            "failing.py",
            indoc! {r#"
                class Bad:
                    def __set_name__(self, owner: type, name: str) -> None:
                        raise ValueError(f"no {name}")


                class Uses:
                    field = Bad()


                VALUE = 3
            "#},
        ),
    ]);
}

#[test]
fn rejects_a_name_that_a_hook_reads_before_its_definition() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Base:
            def __init_subclass__(cls) -> None:
                print(Late.__name__)


        class Named:
            def __set_name__(self, owner: type, name: str) -> None:
                print(early())


        VALUE = Named()


        class Holder:
            x = VALUE


        def early() -> str:
            return "ran"


        class Late(Base):
            pass
    "#}), @"
    input.py:3:15: error[possibly-unbound] reading `Late` where its definition may not have run is not supported
    input.py:8:15: error[possibly-unbound] calling `early` where its definition may not have run is not supported
    ");
}

#[test]
fn rejects_values_that_can_hide_a_set_name() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        class Field:
            def __set_name__(self, owner: type, name: str) -> None:
                print(name)

            def __call__(self, x: int) -> int:
                return x


        def wrap(f: Callable[[int], int]) -> Callable[[int], int]:
            return Field()


        def hide() -> object:
            return Field()


        def double(x: int) -> int:
            return x * 2


        class Holder:
            hidden = hide()
            wrapped = wrap(double)
            inside = [Field()]
    "}), @"
    input.py:25:5: error[unsupported-operation] a class attribute whose type does not show whether its value has `__set_name__` is not supported yet
    input.py:26:5: error[unsupported-operation] a class attribute whose type does not show whether its value has `__set_name__` is not supported yet
    ");
}

#[test]
fn rejects_other_forms_of_the_hooks() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Static:
            @staticmethod
            def __init_subclass__() -> None:
                print("static")


        class Async:
            async def __init_subclass__(cls) -> None:
                print("async")

            def __set_name__(self, owner: type, name: str, extra: int = 0) -> None:
                print("extra")


        options: dict[str, int] = {}


        class Base:
            def __init_subclass__(cls, **options: int) -> None:
                print(options)

            def again(self) -> None:
                self.__init_subclass__()


        class Unpacks(Base, **options):
            pass
    "#}), @"
    input.py:3:9: error[unsupported-syntax] decorator on `__init_subclass__` is not supported
    input.py:8:15: error[unsupported-syntax] `async` method `__init_subclass__` is not supported yet
    input.py:11:9: error[unsupported-syntax] `__set_name__` with parameters other than the 3 that Python passes by position is not supported
    input.py:23:9: error[unsupported-syntax] attribute `__init_subclass__` is not supported yet
    input.py:26:21: error[unsupported-syntax] unpacking keyword arguments in a class statement is not supported yet
    ");
}

#[test]
fn values_that_a_hook_replaces_live_until_the_class_statement_ends() {
    differential::compare(indoc! {r#"
        events: list[str] = []
        owners: list[type["Held"]] = []


        class Victim:
            def __init__(self, name: str) -> None:
                self.name = name

            def __del__(self) -> None:
                events.append(self.name)


        class Swap:
            def __set_name__(self, owner: type["Held"], name: str) -> None:
                owners.append(owner)
                owner.early = None
                print("swap", events)


        class Observe:
            def __set_name__(self, owner: type["Held"], name: str) -> None:
                print("observe", events)


        class Base:
            def __init_subclass__(cls) -> None:
                for owner in owners:
                    owner.late = None
                print("init", events)


        class Held(Base):
            late: Victim | None = Victim("late")
            early: Victim | None = Victim("early")
            first = Swap()
            second = Observe()


        print("end", events)
    "#});
}

#[test]
fn rejects_an_iterator_that_can_hide_a_set_name() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from collections.abc import Iterator


        class Steps:
            def __iter__(self) -> "Steps":
                return self

            def __next__(self) -> int:
                raise StopIteration

            def __set_name__(self, owner: type, name: str) -> None:
                print("steps", name)


        def make() -> Iterator[int]:
            return Steps()


        class C:
            field = make()
    "#}), @"input.py:20:5: error[unsupported-operation] a class attribute whose type does not show whether its value has `__set_name__` is not supported yet");
}

#[test]
fn rejects_a_set_name_that_does_not_accept_its_arguments() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        class Other:
            pass


        class Number:
            def __set_name__(self, owner: type, name: int) -> None:
                print(name)


        class Owned:
            def __set_name__(self, owner: type[Other], name: str) -> None:
                print(name)


        class Made:
            def __set_name__(self, owner: Callable[[], object], name: str) -> None:
                print(name)


        class Holder:
            number = Number()
            owned = Owned()
            made = Made()
    "}), @"
    input.py:24:5: error[unsupported-operation] a `__set_name__` whose annotations do not accept the class and the name is not supported
    input.py:25:5: error[unsupported-operation] a `__set_name__` whose annotations do not accept the class and the name is not supported
    input.py:26:5: error[unsupported-operation] a `__set_name__` whose annotations do not accept the class and the name is not supported
    ");
}

#[test]
fn a_class_statement_holds_its_arguments_until_the_hook_returns() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable, Iterable


        class Token:
            def __del__(self) -> None:
                print("drop")


        def double(n: int) -> int:
            return n * 2


        class Loose:
            def __init_subclass__(cls, **kwargs: object) -> None:
                kwargs.clear()
                print("hook")


        class First(Loose, token=Token()):
            pass


        class Strict:
            def __init_subclass__(
                cls,
                token: Token | None,
                call: Callable[[int], int],
                items: Iterable[int],
                text: str = "",
            ) -> None:
                token = None
                print("hook", token, call(2), list(items), text)


        class Second(Strict, token=Token(), call=double, items=[n for n in (1, 2)], text=str(3)):
            pass


        print("end")
    "#});
}

#[test]
fn the_result_of_a_hook_drops_before_the_arguments_of_the_class_statement() {
    differential::compare(indoc! {r#"
        class Token:
            def __init__(self, name: str) -> None:
                self.name = name

            def __del__(self) -> None:
                print("drop", self.name)


        class Field:
            def __init__(self, name: str) -> None:
                self.name = name

            def __set_name__(self, owner: type, name: str) -> Token:
                print("set", name)
                return Token("result of " + name)


        class Base:
            def __init_subclass__(cls, token: Token) -> Token:
                print("init")
                return Token("result")


        class Child(Base, token=Token("argument")):
            first = Field("a")
            second = Field("b")


        print("end")
    "#});
}

#[test]
fn rejects_an_assignment_expression_that_binds_a_class_attribute() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        value = 1


        class Base:
            def __init_subclass__(cls) -> None:
                print(value)


        class Model(Base):
            outer = (value := 2)
            count = len([(listed := 3)])

            def run(self, field: int = (default := 4)) -> None:
                print((local := field) == field, local)
    "}), @"
    input.py:10:14: error[unsupported-syntax] assignment expression in a class body is not supported
    input.py:11:19: error[unsupported-syntax] assignment expression in a class body is not supported
    input.py:13:33: error[unsupported-syntax] assignment expression in a class body is not supported
    ");
}
