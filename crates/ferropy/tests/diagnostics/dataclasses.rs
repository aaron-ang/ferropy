use indoc::indoc;

use crate::report;
use crate::support;

#[test]
fn dataclass_options() {
    let errors = report(indoc! {r#"
        from dataclasses import dataclass

        FLAG = True
        OPTIONS = {"repr": True}


        @dataclass(order=True, frozen=True, unsafe_hash=True)
        class Ordered:
            x: int


        @dataclass(eq=False, match_args=False)
        class Bare:
            x: int


        @dataclass(slots=True, weakref_slot=True)
        class Slotted:
            x: int


        @dataclass(repr=FLAG)
        class Computed:
            x: int


        @dataclass(**OPTIONS)
        class Unpacked:
            x: int


        @dataclass
        @dataclass
        class Twice:
            x: int


        def add(kind: type) -> type:
            return kind


        @add
        @dataclass
        class Other:
            x: int
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:12:22: error[unsupported-syntax] `dataclass` with `match_args=False` is not supported yet
    input.py:17:24: error[unsupported-syntax] `dataclass` with `weakref_slot=True` is not supported yet
    input.py:22:12: error[unsupported-syntax] `dataclass` with an option other than a literal `True` or `False` is not supported
    input.py:27:12: error[unsupported-syntax] `dataclass` with an option other than a literal `True` or `False` is not supported
    input.py:33:1: error[unsupported-syntax] class decorator is not supported yet
    input.py:42:1: error[unsupported-syntax] class decorator is not supported yet
    ");
}

#[test]
fn dataclass_field_options() {
    let errors = report(indoc! {"
        from dataclasses import dataclass, field

        FLAG = True


        @dataclass
        class Item:
            a: int = field(default=1, metadata={})
            b: int = field(default=1, init=FLAG)
            c: int = field(default=1, hash=FLAG)


        g = field(default=1)
        h = field
    "});
    insta::assert_snapshot!(errors, @"
    input.py:8:31: error[unsupported-syntax] `field` with `metadata` is not supported yet
    input.py:9:31: error[unsupported-syntax] `field` with `init` is not supported yet
    input.py:10:31: error[unsupported-syntax] `field` with `hash` is not supported yet
    input.py:13:11: error[unsupported-syntax] keyword argument is not supported yet
    input.py:14:5: error[unsupported-syntax] a function the program does not define as a value is not supported yet
    ");
}

#[test]
fn dataclass_field_arguments() {
    let errors = report(indoc! {r#"
        from dataclasses import dataclass, field

        OPTIONS = {"default": 1}


        @dataclass
        class Item:
            a: int = field(1)
            b: list[int] = field(default=1, default_factory=list)
            c: int = field(**OPTIONS)
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:8:14: error[no-matching-overload] No overload of function `field` matches arguments
    input.py:8:20: error[unsupported-syntax] positional argument of `field` is not supported
    input.py:9:20: error[no-matching-overload] No overload of function `field` matches arguments
    input.py:9:37: error[unsupported-syntax] `field` with both `default` and `default_factory` is not supported
    input.py:10:14: error[no-matching-overload] No overload of function `field` matches arguments
    input.py:10:20: error[unsupported-syntax] `field` with `**` is not supported yet
    ");
}

#[test]
fn dataclass_field_declarations() {
    let errors = report(indoc! {r#"
        from dataclasses import dataclass, field
        from typing import Annotated, ClassVar, Final


        @dataclass
        class Item:
            a: Final = 3
            b: "ClassVar[int]" = 3
            c: Annotated[ClassVar[int], "c"] = 3
            __d: int = 3
            e: int = 3
            e: int = 4
            f: ClassVar[int] = field(default=3)
            (g): int = 3


        @dataclass
        class Order:
            a: int = 3
            b: int
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:7:8: error[unsupported-syntax] `Final` without a type on a dataclass field is not supported
    input.py:8:8: error[unsupported-syntax] `ClassVar` in a dataclass, other than around the whole annotation, is not supported
    input.py:9:8: error[unsupported-syntax] `ClassVar` in a dataclass, other than around the whole annotation, is not supported
    input.py:10:5: error[unsupported-syntax] dataclass field with a private name is not supported
    input.py:12:5: error[unsupported-syntax] `e` as a dataclass field and another kind of attribute is not supported
    input.py:12:5: error[unsupported-syntax] binding `e` twice in a class body is not supported
    input.py:12:5: error[unsupported-syntax] binding the dataclass field `e` twice is not supported
    input.py:13:24: error[unsupported-syntax] `field` for a `ClassVar` is not supported yet
    input.py:13:30: error[unsupported-syntax] keyword argument is not supported yet
    input.py:14:6: error[unsupported-syntax] annotating a name in parentheses in a dataclass is not supported
    input.py:20:5: error[invalid-dataclass-field-order] Required field `b` cannot be defined after fields with default values
    input.py:20:5: error[unsupported-syntax] dataclass field without a default after one with a default is not supported
    ");
}

#[test]
fn dataclass_field_names_that_python_uses() {
    let errors = report(indoc! {r"
        from dataclasses import dataclass, field


        @dataclass
        class Item:
            mro: int
            __doc__: str
            _dflt_x: int
            _HAS_DEFAULT_FACTORY: int
            ｃｌａｓｓ: int
            x: list[int] = field(default_factory=list)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:6:5: error[unsupported-syntax] dataclass field named `mro`, which Python uses itself, is not supported
    input.py:7:5: error[unsupported-syntax] binding `__doc__` in a class body is not supported yet
    input.py:7:5: error[unsupported-syntax] dataclass field named `__doc__`, which Python uses itself, is not supported
    input.py:8:5: error[unsupported-syntax] dataclass field named `_dflt_x`, which Python uses itself, is not supported
    input.py:9:5: error[unsupported-syntax] dataclass field named `_HAS_DEFAULT_FACTORY`, which Python uses itself, is not supported
    input.py:10:5: error[unsupported-syntax] dataclass field named `class`, which Python uses itself, is not supported
    ");
}

#[test]
fn dataclass_keyword_only_markers() {
    let errors = report(indoc! {r#"
        from dataclasses import KW_ONLY, dataclass


        @dataclass
        class Assigned:
            _: KW_ONLY = 1
            x: int


        @dataclass
        class Text:
            _: "KW_ONLY"
            x: int


        @dataclass
        class Repeated:
            _: KW_ONLY
            x: int
            __: KW_ONLY
            y: int
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:6:8: error[unsupported-syntax] `KW_ONLY` other than as the annotation of a name without a value is not supported
    input.py:6:18: error[invalid-assignment] Object of type `Literal[1]` is not assignable to `KW_ONLY`
    input.py:12:8: error[unsupported-syntax] `KW_ONLY` other than as the annotation of a name without a value is not supported
    input.py:17:7: error[duplicate-kw-only] Dataclass has more than one field annotated with `KW_ONLY`
    input.py:18:8: error[unsupported-type] `KW_ONLY` has type KW_ONLY
    input.py:20:9: error[unsupported-syntax] `KW_ONLY` twice in a dataclass is not supported
    ");
}

#[test]
fn init_var_declarations() {
    let errors = report(indoc! {r#"
        import dataclasses
        from dataclasses import KW_ONLY, InitVar, dataclass, field
        from typing import Annotated, ClassVar


        @dataclass
        class Item:
            a: InitVar
            b: "InitVar[int]"
            c: Annotated[InitVar[int], "c"]
            d: InitVar[int] = field(default=1, init=False)
            e: InitVar[list[int]] = field(default_factory=list)


        @dataclass
        class Nested:
            a: InitVar[KW_ONLY]
            b: InitVar[ClassVar[int]]
            c: int


        @dataclass
        class Read:
            a: dataclasses.InitVar[int]


        print(Read(1).a)
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:8:8: error[dynamic-type] `InitVar` has type Unknown
    input.py:8:8: error[invalid-type-form] `InitVar` may not be used without a type argument
    input.py:8:8: error[unsupported-syntax] `InitVar` other than around a whole annotation is not supported
    input.py:9:8: error[unsupported-syntax] `InitVar` other than around a whole annotation is not supported
    input.py:10:8: error[unsupported-syntax] `InitVar` other than around a whole annotation is not supported
    input.py:11:5: error[unsupported-syntax] `InitVar` with `init=False` or a `default_factory` is not supported
    input.py:12:5: error[unsupported-syntax] `InitVar` with `init=False` or a `default_factory` is not supported
    input.py:17:8: error[unsupported-type] `InitVar[KW_ONLY]` has type KW_ONLY
    input.py:17:16: error[unsupported-syntax] `InitVar` around `ClassVar` or `KW_ONLY` is not supported
    input.py:18:16: error[unsupported-syntax] `InitVar` around `ClassVar` or `KW_ONLY` is not supported
    input.py:27:7: error[missing-attribute] Object of type `Read` has no attribute `a`
    ");
}

#[test]
fn dataclass_bases() {
    let errors = report(indoc! {r#"
        from dataclasses import dataclass
        from typing import Generic, TypeVar

        T = TypeVar("T")


        @dataclass
        class Failure(Exception):
            x: int


        @dataclass
        class Box(Generic[T]):
            x: T


        @dataclass(frozen=True)
        class Frozen:
            x: int


        class Plain(Frozen):
            pass


        @dataclass
        class Thawed(Frozen):
            pass


        @dataclass
        class Open:
            x: int


        @dataclass(frozen=True)
        class Closed(Open):
            pass


        @dataclass
        class Initialized:
            x: int

            def __init__(self) -> None:
                self.x = 1


        @dataclass
        class More(Initialized):
            y: int = 1
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:8:7: error[unsupported-syntax] dataclass with a base class from outside the program is not supported yet
    input.py:22:7: error[unsupported-syntax] class that inherits from a dataclass with `frozen` and is not one is not supported yet
    input.py:27:7: error[unsupported-syntax] dataclass whose `frozen` differs from that of a base class is not supported
    input.py:27:7: error[invalid-frozen-dataclass-subclass] Non-frozen dataclass `Thawed` cannot inherit from frozen dataclass `Frozen`
    input.py:37:7: error[unsupported-syntax] dataclass whose `frozen` differs from that of a base class is not supported
    input.py:37:7: error[invalid-frozen-dataclass-subclass] Frozen dataclass `Closed` cannot inherit from non-frozen dataclass `Open`
    input.py:50:7: error[unsupported-syntax] dataclass with a base class that is one without a generated `__init__` is not supported yet
    ");
}

#[test]
fn frozen_dataclasses_with_bases_that_change() {
    let errors = report(indoc! {"
        from dataclasses import dataclass
        from typing import TypeVar


        class Method:
            x: int = 1

            def reset(self) -> None:
                self.x = 0


        class Outside:
            x: int = 1


        class Generic:
            x: int = 1


        class Deleted:
            x: int = 1


        class Either:
            x: int = 1


        class Read:
            x: int = 1

            def get(self) -> int:
                return self.x


        T = TypeVar('T', bound=Generic)


        def change(item: Outside) -> None:
            item.x += 1


        def generic(item: T) -> T:
            item.x = 2
            return item


        def delete(item: Deleted) -> None:
            del item.x


        def either(item: Either | None) -> None:
            if item:
                item.x, _ = 1, 2


        @dataclass(frozen=True)
        class A(Method):
            y: int


        @dataclass(frozen=True)
        class B(Outside):
            y: int


        @dataclass(frozen=True)
        class C(Generic):
            y: int


        @dataclass(frozen=True)
        class D(Deleted):
            y: int


        @dataclass(frozen=True)
        class E(Either):
            y: int


        @dataclass(frozen=True)
        class F(Read):
            y: int
    "});
    insta::assert_snapshot!(errors, @"
    input.py:43:5: error[unsupported-syntax] attribute access is not supported yet
    input.py:57:7: error[unsupported-syntax] frozen dataclass with a base class whose attributes code assigns is not supported yet
    input.py:62:7: error[unsupported-syntax] frozen dataclass with a base class whose attributes code assigns is not supported yet
    input.py:72:7: error[unsupported-syntax] frozen dataclass with a base class whose attributes code assigns is not supported yet
    input.py:77:7: error[unsupported-syntax] frozen dataclass with a base class whose attributes code assigns is not supported yet
    ");
}

#[test]
fn dataclass_bases_with_slots() {
    let errors = report(indoc! {r#"
        from dataclasses import dataclass


        @dataclass
        class Open:
            x: int


        @dataclass(slots=True)
        class Slotted(Open):
            y: int


        @dataclass(slots=True)
        class Alone:
            x: int = 1


        @dataclass
        class Unslotted(Alone):
            y: int = 1


        class Hooked:
            def __init_subclass__(cls) -> None:
                print("hook")


        @dataclass(slots=True)
        class Several(Alone, Hooked):
            pass


        @dataclass
        class Hooking(Hooked):
            x: int = 1


        class Second:
            pass


        @dataclass(slots=True)
        class Both(Alone, Second):
            pass


        @dataclass(slots=True, init=False)
        class Unset(Alone):
            def __init__(self) -> None:
                pass


        @dataclass(slots=True, init=False)
        class Added(Alone):
            y: int = 1


        class Plain(Alone):
            pass


        print(Plain.x)
        Plain.x = 4
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:10:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:20:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:30:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:35:7: error[unsupported-syntax] dataclass that inherits an `__init_subclass__` is not supported yet
    input.py:44:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:49:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:55:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:59:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:63:7: error[unsupported-syntax] attribute `x` of a dataclass with `slots` is not supported yet
    input.py:64:1: error[invalid-assignment] Object of type `Literal[4]` is not assignable to attribute `x` of type `MemberDescriptorType`
    input.py:64:1: error[unsupported-syntax] attribute `x` of a dataclass with `slots` is not supported yet
    ");
}

// Each class is a case where an object lacks a field that a class gives a value.
#[test]
fn inheritance_with_partial_dataclasses() {
    let errors = report(indoc! {"
        from dataclasses import dataclass, field


        def fail() -> int:
            raise ValueError


        @dataclass
        class Base:
            x: int
            y: int = field(default_factory=fail)


        @dataclass(init=False)
        class Finalized(Base):
            y: int = 0

            def __del__(self) -> None:
                print(self.x)


        class Plain:
            x: list[int] = [7]


        @dataclass(slots=True, init=False)
        class Masked(Plain):
            x: list[int] = field(default_factory=list)


        @dataclass(init=False)
        class Empty:
            x: int = 1


        class Child(Empty):
            pass


        print(Masked().x)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:15:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:27:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:36:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    ");
}

#[test]
fn dataclass_fields_of_bases() {
    let errors = report(indoc! {r#"
        from dataclasses import InitVar, dataclass, field
        from typing import ClassVar


        def make() -> int:
            return 1


        @dataclass
        class Base:
            x: int = 1


        @dataclass
        class Late(Base):
            y: int


        @dataclass
        class Bare(Base):
            x: int


        @dataclass
        class Shared(Base):
            x: ClassVar[int] = 3


        @dataclass
        class Given(Base):
            x: InitVar[int] = 3


        class Computed(Base):
            @property
            def x(self) -> int:
                return 1


        class Labeled:
            label = "a"


        @dataclass
        class Label(Labeled):
            label: str


        @dataclass
        class Made:
            x: int = field(default_factory=make, init=False)


        @dataclass
        class Making(Made):
            y: int = field(default_factory=make)
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:16:5: error[invalid-dataclass-field-order] Required field `y` cannot be defined after fields with default values
    input.py:16:5: error[unsupported-syntax] dataclass field without a default after one with a default is not supported
    input.py:21:5: error[unsupported-syntax] `x` as a dataclass field without a default and a value in a base class is not supported
    input.py:25:7: error[unsupported-syntax] `x` as a dataclass field and an annotated name that is none is not supported
    input.py:26:5: error[incompatible-attribute-override] Invalid override of attribute `x`: class variable cannot override instance variable `Base.x`
    input.py:31:5: error[unsupported-syntax] `x` as both a dataclass field and an `InitVar` is not supported
    input.py:34:7: error[unsupported-syntax] `x` as a dataclass field and another kind of attribute is not supported
    input.py:36:9: error[incompatible-property-override] Invalid override of attribute `x`: Read-only attribute overrides a writable attribute
    input.py:36:9: error[unsupported-syntax] overriding `x` of `Base` with another kind of attribute is not supported
    input.py:46:5: error[unsupported-syntax] `label` as a dataclass field without a default and a value in a base class is not supported
    input.py:55:7: error[unsupported-syntax] `default_factory` that runs code for a keyword-only field or one with `init=False` before one for another field is not supported yet
    ");
}

#[test]
fn inherited_constructors() {
    let errors = report(indoc! {r#"
        from dataclasses import dataclass, field


        def fail() -> int:
            raise ValueError


        @dataclass
        class Base:
            x: int
            y: int = field(default_factory=fail)


        class Child(Base):
            def __init__(self) -> None:
                super().__init__(1)


        @dataclass(init=False)
        class Hooked(Base):
            def __post_init__(self) -> None:
                print("hook")


        @dataclass
        class Other:
            z: int = 1

            def __post_init__(self) -> None:
                print("other")


        class Both(Base, Other):
            pass


        class Custom(Base, Other):
            def __init__(self) -> None:
                self.x = 1


        @dataclass
        class Repeated(Other):
            def __post_init__(self) -> None:
                super().__init__(2)
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:16:9: error[unsupported-syntax] `super` call of a generated `__init__` with a `default_factory` that runs code is not supported yet
    input.py:20:7: error[unsupported-syntax] `__post_init__` in a class that inherits the generated `__init__` of a class without it is not supported
    input.py:20:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:33:7: error[unsupported-syntax] `__post_init__` in a class that inherits the generated `__init__` of a class without it is not supported
    input.py:37:7: error[unsupported-syntax] `__post_init__` in a class that inherits the generated `__init__` of a class without it is not supported
    input.py:45:9: error[unsupported-syntax] `super` call of a generated `__init__` outside an `__init__` is not supported yet
    ");
}

// ty takes the default of `Right`, and Python the field that `Left` inherits.
#[test]
fn dataclass_field_that_several_bases_declare() {
    let errors = report(indoc! {"
        from dataclasses import dataclass


        @dataclass
        class Base:
            x: int


        @dataclass
        class Left(Base):
            y: int = 1


        @dataclass
        class Right(Base):
            x: int = 2


        @dataclass
        class Both(Left, Right):
            pass


        print(Both())
    "});
    insta::assert_snapshot!(errors, @"input.py:20:7: error[unsupported-syntax] `x` as a dataclass field that several base classes declare is not supported");
}

#[test]
fn dataclass_defaults() {
    let errors = report(indoc! {"
        from dataclasses import dataclass, field


        @dataclass
        class Point:
            x: int


        @dataclass
        class Item:
            a: list[int] = []
            b: list[int] = field(default=[1])
            c: Point = Point(1)
            d: tuple[object, ...] = ([],)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:11:20: error[unsupported-syntax] dataclass default whose type is not known to be hashable is not supported
    input.py:12:34: error[unsupported-syntax] dataclass default whose type is not known to be hashable is not supported
    input.py:13:16: error[unsupported-syntax] dataclass default whose type is not known to be hashable is not supported
    input.py:13:16: error[unsupported-syntax] default whose `__repr__` can run code in a dataclass without a docstring is not supported
    ");
}

#[test]
fn dataclass_defaults_of_recursive_types() {
    let source = indoc! {"
        from dataclasses import dataclass

        type Tree = int | list[Tree]


        def make() -> Tree:
            return 1


        @dataclass
        class Item:
            tree: Tree = make()
    "};
    let arguments = ["--output-format", "concise", "--python-version", "3.12"];
    insta::assert_snapshot!(support::errors(&support::rejection(source, &arguments)), @"input.py:12:18: error[unsupported-syntax] dataclass default whose type is not known to be hashable is not supported");
}

// `dataclass` puts the signature, with the defaults, in the docstring.
#[test]
fn dataclass_defaults_whose_repr_runs_code() {
    let errors = report(indoc! {r#"
        from dataclasses import dataclass


        class Loud:
            def __repr__(self) -> str:
                print("repr")
                return "Loud"


        @dataclass
        class Item:
            a: Loud = Loud()
            b: object = (1, Loud())


        @dataclass
        class Own:
            a: int

            def __init__(self, a: Loud = Loud()) -> None:
                self.a = 1


        @dataclass
        class Documented:
            "The decorator makes no docstring."

            a: Loud = Loud()


        @dataclass(init=False)
        class Inherited(Documented):
            pass


        class Plain:
            def __init__(self, a: Loud = Loud()) -> None:
                pass


        @dataclass(init=False)
        class Handwritten(Plain):
            pass
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:12:15: error[unsupported-syntax] default whose `__repr__` can run code in a dataclass without a docstring is not supported
    input.py:13:17: error[unsupported-syntax] default whose `__repr__` can run code in a dataclass without a docstring is not supported
    input.py:20:34: error[unsupported-syntax] default whose `__repr__` can run code in a dataclass without a docstring is not supported
    input.py:32:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    input.py:42:7: error[unsupported-syntax] inheritance with a dataclass that has `slots=True` or `init=False` is not supported yet
    ");
}

// Until the decorator runs, the name holds what `field` returned.
#[test]
fn dataclass_field_reads_in_the_class_body() {
    let errors = report(indoc! {"
        from dataclasses import dataclass, field


        @dataclass
        class Item:
            a: int = field(default=3)
            b: int = a
    "});
    insta::assert_snapshot!(errors, @"input.py:7:14: error[unsupported-operation] reading `a` where the class body that also binds it cannot give its value is not supported");
}

#[test]
fn dataclass_factories() {
    let errors = report(indoc! {r#"
        from dataclasses import dataclass, field


        def make() -> list[int]:
            print("make")
            return []


        @dataclass
        class Finalized:
            a: list[int] = field(default_factory=make)

            def __del__(self) -> None:
                print("del")


        @dataclass
        class Mixed:
            a: list[int] = field(default_factory=make, kw_only=True)
            b: list[int] = field(default_factory=make)


        @dataclass
        class Slotted:
            __slots__ = ("a",)
            a: list[int] = field(default_factory=list)


        @dataclass
        class Unlisted:
            __slots__ = ("a",)
            a: int
            b: int


        print(Finalized.a)
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:11:5: error[unsupported-syntax] `default_factory` that runs code in a class with a `__del__` is not supported yet
    input.py:19:5: error[unsupported-syntax] `default_factory` that runs code for a keyword-only field or one with `init=False` before one for another field is not supported yet
    input.py:26:5: error[invalid-assignment] Class variable `a` conflicts with an instance slot
    input.py:26:20: error[unsupported-syntax] `field` in a class with `__slots__` is not supported
    input.py:33:5: error[unsupported-syntax] dataclass field `b`, which `__slots__` leaves out, is not supported
    input.py:36:7: error[unsupported-syntax] attribute `a` of a class whose body does not assign it is not supported yet
    ");
}

#[test]
fn dataclass_fields_beside_set_name() {
    let errors = report(indoc! {"
        from dataclasses import dataclass, field


        class Named:
            def __set_name__(self, owner: type, name: str) -> None:
                pass


        @dataclass
        class Item:
            a: int = field(default=3)
    "});
    insta::assert_snapshot!(errors, @"input.py:11:14: error[unsupported-syntax] `field` in a program with a `__set_name__` is not supported");
}

#[test]
fn dataclass_field_of_an_iterable() {
    let errors = report(indoc! {"
        from collections.abc import Iterable
        from dataclasses import dataclass


        @dataclass
        class Item:
            a: Iterable[int]


        print(sum(Item([1]).a))
    "});
    insta::assert_snapshot!(errors, @"input.py:7:5: error[unsupported-operation] storing a borrowed function or an `Iterable` in an attribute is not supported yet");
}

#[test]
fn post_init() {
    let errors = report(indoc! {"
        from dataclasses import InitVar, dataclass


        class Plain:
            def __post_init__(self) -> None:
                pass


        @dataclass
        class Taking:
            x: int

            def __post_init__(self, y: int) -> None:
                pass


        @dataclass
        class Ignoring:
            x: InitVar[int]

            def __post_init__(self) -> None:
                pass


        @dataclass
        class Static:
            @staticmethod
            def __post_init__() -> None:
                pass


        @dataclass
        class Waiting:
            async def __post_init__(self) -> None:
                pass


        @dataclass
        class Bound:
            __post_init__ = print
    "});
    insta::assert_snapshot!(errors, @"
    input.py:5:9: error[unsupported-syntax] method `__post_init__` outside a dataclass is not supported yet
    input.py:13:9: error[invalid-dataclass-post-init] Invalid `__post_init__` signature for dataclass `Taking`
    input.py:13:9: error[unsupported-syntax] `__post_init__` whose parameters do not match the `InitVar` fields is not supported
    input.py:21:9: error[invalid-dataclass-post-init] Invalid `__post_init__` signature for dataclass `Ignoring`
    input.py:21:9: error[unsupported-syntax] `__post_init__` whose parameters do not match the `InitVar` fields is not supported
    input.py:28:9: error[invalid-dataclass-post-init] Invalid `__post_init__` signature for dataclass `Static`
    input.py:28:9: error[unsupported-syntax] decorator on `__post_init__` is not supported
    input.py:34:15: error[unsupported-syntax] `async` method `__post_init__` is not supported yet
    input.py:40:5: error[unsupported-syntax] binding `__post_init__` in a class body is not supported yet
    ");
}

#[test]
fn generated_methods_as_attributes() {
    let errors = report(indoc! {"
        from dataclasses import dataclass


        @dataclass
        class Item:
            x: int

            def __post_init__(self) -> None:
                pass


        item = Item(1)
        Item.__init__(item, 2)
        item.__init__(2)
        item.__post_init__()
        print(item.__eq__(item))
        make = Item.__init__
        text = Item.__repr__
        print(Item.__dataclass_fields__, Item.__match_args__, Item.__doc__)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:13:1: error[unsupported-syntax] calling the `__init__` of a dataclass is not supported yet
    input.py:14:1: error[unsupported-syntax] attribute `__init__` is not supported yet
    input.py:15:1: error[unsupported-syntax] attribute `__post_init__` is not supported yet
    input.py:16:7: error[unsupported-syntax] attribute `__eq__` is not supported yet
    input.py:17:8: error[unsupported-syntax] attribute `__init__` is not supported yet
    input.py:18:8: error[unsupported-syntax] attribute `__repr__` is not supported yet
    input.py:19:7: error[unsupported-syntax] attribute `__dataclass_fields__` is not supported yet
    input.py:19:34: error[unsupported-syntax] attribute `__match_args__` is not supported yet
    input.py:19:55: error[unsupported-syntax] attribute `__doc__` is not supported yet
    ");
}

#[test]
fn dataclasses_functions() {
    let errors = report(indoc! {r#"
        import dataclasses
        from dataclasses import asdict, astuple, dataclass, fields, is_dataclass, replace


        @dataclass
        class Item:
            x: int


        print(asdict(Item(1)), astuple(Item(1)), fields(Item), is_dataclass(Item))
        print(replace(Item(1), x=2), dataclasses.replace(Item(1), x=2))
        Made = dataclasses.make_dataclass("Made", ["x"])
        decorate = dataclass
        dataclass(Item)
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:2:25: error[unsupported-syntax] `dataclasses.asdict` is not supported yet
    input.py:2:33: error[unsupported-syntax] `dataclasses.astuple` is not supported yet
    input.py:2:53: error[unsupported-syntax] `dataclasses.fields` is not supported yet
    input.py:2:61: error[unsupported-syntax] `dataclasses.is_dataclass` is not supported yet
    input.py:2:75: error[unsupported-syntax] `dataclasses.replace` is not supported yet
    input.py:11:24: error[unsupported-syntax] keyword argument is not supported yet
    input.py:11:30: error[unsupported-syntax] `dataclasses.replace` is not supported yet
    input.py:11:59: error[unsupported-syntax] keyword argument is not supported yet
    input.py:12:8: error[unsupported-syntax] `dataclasses.make_dataclass` is not supported yet
    input.py:13:12: error[unsupported-syntax] a function the program does not define as a value is not supported yet
    ");
}

#[test]
fn dataclass_names_that_only_ty_imports() {
    let errors = report(indoc! {"
        from __future__ import annotations

        from typing import TYPE_CHECKING

        import dataclasses

        if TYPE_CHECKING:
            from dataclasses import KW_ONLY, dataclass, field
            from typing import Annotated, ClassVar


        @dataclass
        class Decorated:
            x: int


        @dataclasses.dataclass
        class Item:
            a: ClassVar[int] = 1
            b: int = field(default=2)


        @dataclasses.dataclass
        class Marked:
            _: KW_ONLY
            x: int


        @dataclasses.dataclass
        class Made:
            x: list[int] = dataclasses.field(default_factory=list[Annotated[int, 1]])
    "});
    insta::assert_snapshot!(errors, @"
    input.py:12:2: error[possibly-unbound] reading `dataclass` before every path assigns it is not supported
    input.py:19:8: error[possibly-unbound] reading `ClassVar` before every path assigns it is not supported
    input.py:20:14: error[possibly-unbound] reading `field` before every path assigns it is not supported
    input.py:25:8: error[possibly-unbound] reading `KW_ONLY` before every path assigns it is not supported
    input.py:31:59: error[possibly-unbound] reading `Annotated` before every path assigns it is not supported
    ");
}

#[test]
fn suppressed_errors_in_dataclasses() {
    let errors = report(indoc! {r#"
        from dataclasses import dataclass, field


        @dataclass
        class Item:
            a: int
            b: list[int] = None  # type: ignore
            c: int = field(default="a")  # type: ignore
            d: int = field(default_factory=list)  # type: ignore


        print(Item("a"))  # type: ignore
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:7:20: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:8:14: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:9:14: error[unsupported-syntax] suppressing the type error `no-matching-overload` is not supported
    input.py:12:12: error[unsupported-syntax] suppressing the type error `invalid-argument-type` is not supported
    ");
}

#[test]
fn dataclass_options_that_conflict() {
    let errors = report(indoc! {r#"
        from __future__ import annotations

        from dataclasses import dataclass


        class Key:
            def __lt__(self, other: Key) -> bool:
                return True


        @dataclass(order=True)
        class Ordered:
            key: Key
            other: Key | None = None


        @dataclass(unsafe_hash=True)
        class Hashed:
            a: int

            def __hash__(self) -> int:
                return 1


        @dataclass(order=True, eq=False)
        class Unequal:
            a: int


        @dataclass(order=True)
        class Defined:
            a: int

            def __lt__(self, other: Defined) -> bool:
                return True


        @dataclass(slots=True)
        class Slotted:
            __slots__ = ("a",)
            a: int
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:14:12: error[unsupported-operation] ordering `Key | None` values with `<` is not supported
    input.py:17:1: error[unsupported-syntax] `dataclass` with `unsafe_hash` in a class with a `__hash__` is not supported
    input.py:25:2: error[invalid-dataclass] `order=True` requires `eq=True`
    input.py:34:5: error[invalid-dataclass-override] Cannot overwrite attribute `__lt__` in dataclass `Defined` with `order=True`
    input.py:39:7: error[invalid-dataclass] Dataclass `Slotted` cannot combine `slots=True` with manually assigned `__slots__`
    ");
}

#[test]
fn changes_of_frozen_dataclasses() {
    let errors = report(indoc! {r#"
        from __future__ import annotations

        from dataclasses import dataclass, field


        @dataclass(frozen=True)
        class Frozen:
            a: int
            b: list[int] = field(default_factory=list)

            def grow(self) -> None:
                self.b += [1]


        @dataclass
        class Open:
            a: int


        def either(value: Frozen | Open) -> None:
            value.a = 5


        item = Frozen(1)
        for item.a in [1, 2]:
            pass
        del item.a
        setattr(item, "a", 3)
        object.__setattr__(item, "a", 4)
        name = "a"
        object.__setattr__(item, name, 4)
        object.__delattr__(item, "a")
        put = object.__setattr__
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:7:7: error[unsupported-syntax] `setattr` or `delattr` of a frozen dataclass is not supported yet
    input.py:12:9: error[invalid-assignment] Property `b` defined in `Self@grow` is read-only
    input.py:21:5: error[invalid-assignment] Object of type `Literal[5]` is not assignable to attribute `a` on type `Frozen | Open`
    input.py:25:5: error[invalid-assignment] Property `a` defined in `Frozen` is read-only
    input.py:27:5: error[invalid-assignment] Cannot delete attribute `a` on type `Frozen` whose `__delattr__` method returns `Never`/`NoReturn`
    input.py:31:1: error[unsupported-operation] `object.__setattr__` other than with a literal name is not supported yet
    input.py:32:1: error[unsupported-operation] method `__delattr__` of `<class 'object'>` is not supported
    input.py:33:7: error[unsupported-syntax] attribute access is not supported yet
    ");
}

#[test]
fn reads_that_show_the_slots_of_a_dataclass() {
    let errors = report(indoc! {r"
        from __future__ import annotations

        from dataclasses import dataclass


        @dataclass(slots=True)
        class Item:
            a: int
            b: int = 3
            c: int = 4

            @classmethod
            def read(cls) -> object:
                return cls.b

            def text(self) -> str:
                return super().__repr__()


        @dataclass(slots=True)
        class Unset:
            a: int = 3

            def __init__(self) -> None:
                pass


        item = Item(1)
        print(Item.b, type(item).b, [Item][0].b)
        Item.b = 4
        del item.c
        item.d = 3
    "});
    insta::assert_snapshot!(errors, @"
    input.py:9:14: error[unsupported-syntax] default in a dataclass with `slots` for a field that code deletes or sets on the class is not supported
    input.py:10:14: error[unsupported-syntax] default in a dataclass with `slots` for a field that code deletes or sets on the class is not supported
    input.py:14:16: error[unsupported-syntax] attribute `b` of a dataclass with `slots` is not supported yet
    input.py:17:16: error[unsupported-syntax] `super` or `__class__` in a dataclass with `slots` is not supported
    input.py:22:14: error[unsupported-syntax] default in a dataclass with `slots` but no generated `__init__` is not supported
    input.py:29:7: error[unsupported-syntax] attribute `b` of a dataclass with `slots` is not supported yet
    input.py:29:15: error[unsupported-syntax] attribute `b` of a dataclass with `slots` is not supported yet
    input.py:29:29: error[unsupported-syntax] attribute `b` of a dataclass with `slots` is not supported yet
    input.py:30:1: error[invalid-assignment] Object of type `Literal[4]` is not assignable to attribute `b` of type `MemberDescriptorType`
    input.py:30:1: error[unsupported-syntax] attribute `b` of a dataclass with `slots` is not supported yet
    input.py:32:1: error[missing-attribute] Unresolved attribute `d` on type `Item`
    input.py:32:1: error[unsupported-syntax] assigning attribute `d`, which `__slots__` leaves out is not supported
    ");
}

#[test]
fn dataclass_slots_beside_set_name() {
    let errors = report(indoc! {r"
        from dataclasses import dataclass


        class Named:
            def __set_name__(self, owner: type, name: str) -> None:
                print(name)


        @dataclass(slots=True)
        class Item:
            a: int
    "});
    insta::assert_snapshot!(errors, @"input.py:10:7: error[unsupported-syntax] `dataclass` with `slots` in a program with a `__set_name__` is not supported");
}

#[test]
fn dataclass_inheritance_in_a_function() {
    let errors = report(indoc! {"
        from dataclasses import dataclass


        @dataclass
        class Base:
            a: int


        def make(n: int) -> Base:
            @dataclass
            class Item(Base):
                b: int = n

            class Plain(Item):
                pass

            return Plain(1)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:11:11: error[unsupported-syntax] inheritance with a dataclass in a function is not supported yet
    input.py:14:11: error[unsupported-syntax] inheritance with a dataclass in a function is not supported yet
    ");
}

#[test]
fn dataclass_fields_and_descriptors() {
    let errors = report(indoc! {"
        from dataclasses import dataclass


        class Ten:
            def __get__(self, instance: object, owner: type | None = None) -> int:
                return 10


        class Plain:
            a = Ten()


        @dataclass
        class Hidden(Plain):
            a: int


        @dataclass
        class Given:
            a: Ten = Ten()


        @dataclass
        class Derived(Given):
            b: int = 1
    "});
    insta::assert_snapshot!(errors, @"
    input.py:15:5: error[unsupported-syntax] `a` as a dataclass field and another kind of attribute is not supported
    input.py:20:5: error[unsupported-syntax] `a` as a dataclass field and another kind of attribute is not supported
    input.py:24:7: error[unsupported-syntax] `a` as a dataclass field and another kind of attribute is not supported
    ");
}

#[test]
fn dataclass_field_options_in_a_function() {
    let errors = report(indoc! {"
        from __future__ import annotations
        from dataclasses import dataclass, field


        def make() -> int:
            return 7


        def local() -> None:
            from dataclasses import KW_ONLY, InitVar
            from typing import ClassVar

            @dataclass
            class First:
                x: InitVar[int]

            @dataclass
            class Second:
                x: ClassVar[int] = 1

            @dataclass
            class Third:
                _: KW_ONLY
                x: int

            @dataclass
            class Fourth:
                x: int = field(init=False, default_factory=make)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:15:12: error[unsupported-syntax] `field`, `InitVar`, `ClassVar` or `KW_ONLY` for a dataclass in a function is not supported yet
    input.py:19:12: error[unsupported-syntax] `field`, `InitVar`, `ClassVar` or `KW_ONLY` for a dataclass in a function is not supported yet
    input.py:23:12: error[unsupported-syntax] `field`, `InitVar`, `ClassVar` or `KW_ONLY` for a dataclass in a function is not supported yet
    input.py:28:18: error[unsupported-syntax] `field`, `InitVar`, `ClassVar` or `KW_ONLY` for a dataclass in a function is not supported yet
    ");
}

#[test]
fn dataclass_fields_and_class_variables_of_several_bases() {
    let errors = report(indoc! {"
        from dataclasses import dataclass
        from typing import ClassVar, Final


        @dataclass
        class Field:
            a: int = 1


        @dataclass
        class Variable:
            a: ClassVar[int] = 5


        @dataclass
        class First(Variable, Field):
            pass


        @dataclass
        class Second(Field, Variable):
            pass


        @dataclass
        class Third(Variable):
            a: Final[int] = 2
    "});
    insta::assert_snapshot!(errors, @"
    input.py:16:7: error[unsupported-syntax] `a` as a dataclass field and an annotated name that is none is not supported
    input.py:21:7: error[unsupported-syntax] `a` as a dataclass field and an annotated name that is none is not supported
    input.py:27:5: error[unsupported-syntax] `a` as a dataclass field and an annotated name that is none is not supported
    ");
}

#[test]
fn dataclasses_with_metaclasses() {
    let errors = report(indoc! {"
        from dataclasses import dataclass, field


        class Meta(type):
            @property
            def x(cls) -> int:
                return 9


        @dataclass
        class Base(metaclass=Meta):
            pass


        @dataclass
        class Derived(Base):
            x: int = field(default=2, repr=False)


        class Plain(Derived):
            pass
    "});
    insta::assert_snapshot!(errors, @"
    input.py:11:7: error[unsupported-syntax] dataclass with a metaclass is not supported yet
    input.py:16:7: error[unsupported-syntax] dataclass with a metaclass is not supported yet
    ");
}
