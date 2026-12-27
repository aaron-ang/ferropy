//! Class patterns in `match` statements.

use indoc::indoc;

use crate::differential;

#[test]
fn built_in_classes_match_their_instances() {
    differential::compare(indoc! {r#"
        from __future__ import annotations

        from typing import TypeVar

        T = TypeVar("T")


        class Point:
            __match_args__ = ("x", "y")

            def __init__(self, x: int, y: int) -> None:
                self.x = x
                self.y = y


        class Lazy:
            pass


        def kind(value: int | float | complex | str | bytes | list[int] | tuple[int, ...] | set[int] | frozenset[int] | dict[str, Point] | Point | Lazy | None) -> str:
            match value:
                case bool(b):
                    return f"bool {b}"
                case int(n) if n > 5:
                    return f"big int {n}"
                case int(1 | 2 as n):
                    return f"small {n}"
                case int():
                    return "int"
                case float(f):
                    return f"float {f}"
                case str("a" | "b" as s):
                    return f"ab {s}"
                case str(s):
                    return f"str {s}"
                case bytes(b):
                    return f"bytes {len(b)}"
                case complex():
                    return "complex"
                case list([1, *_]) | tuple((1, *_)):
                    return "starts with 1"
                case list() | tuple() | set() | frozenset():
                    return "container"
                case dict({"k": Point(x=x)}):
                    return f"dict point {x}"
                case dict():
                    return "dict"
                case Point(x=x) as p:
                    return f"point {x} {p.y}"
                case None:
                    return "none"
                case _:
                    return "other"


        for v in [True, 7, 2, 3, 1.5, "a", "zz", b"abc", 1j, [1, 2], (1,), [2], {1}, frozenset([1]), {"k": Point(7, 8)}, {"q": Point(1, 1)}, Point(5, 6), None, Lazy()]:
            print(kind(v))


        def same(x: T) -> T:
            match x:
                case bool():
                    print("bool")
                case int(n):
                    print("int", n)
                case "a":
                    print("a")
                case str(s):
                    print("str", s)
                case list([first, *_]):
                    print("list")
                case Point(x=v):
                    print("point", v)
                case _:
                    print("else")
            return x


        print(same(True), same(1), same("a"), same("b"), same([1]), same(None), same(None))
    "#});
}

#[test]
fn attributes_of_objects() {
    differential::compare(indoc! {r#"
        class Point:
            __match_args__ = ("x", "y")

            def __init__(self, x: int, y: int) -> None:
                self.x = x
                self.y = y


        class Point3(Point):
            __match_args__ = ("x", "y", "z")

            def __init__(self, x: int, y: int, z: float) -> None:
                super().__init__(x, y)
                self.z = z


        class Named(Point):
            kind = "named"

            def __init__(self, name: str) -> None:
                super().__init__(1, 2)
                self.name = name

            @property
            def size(self) -> int:
                print("size of", self.name)
                if self.name == "none":
                    raise AttributeError("no size")
                if self.name == "bad":
                    raise ValueError("bad size")
                return len(self.name)


        def where(p: Point) -> str:
            match p:
                case Point3(0, 0, z):
                    return f"axis {z}"
                case Point3(x, y, z=2.5 as z):
                    return f"plane {x} {y} {z}"
                case Named(size=3 | 4 as n, name=name):
                    return f"short {n} {name}"
                case Named(kind="named", name="none" | "xy"):
                    return "special"
                case Point(0, _):
                    return "y axis"
                case Point(x=x, y=y) if x == y:
                    return f"diagonal {x}"
                case Point(x, y):
                    return f"point {x} {y}"


        for p in [Point3(0, 0, 1.5), Point3(1, 2, 2.5), Point3(4, 4, 1.0), Named("abc"), Named("none"), Named("xy"), Point(0, 3), Point(2, 2), Point(1, 9)]:
            print(where(p))
        try:
            print(where(Named("bad")))
        except ValueError as error:
            print("ValueError", error)
    "#});
}

#[test]
fn nested_objects() {
    differential::compare(indoc! {r#"
        from __future__ import annotations

        from collections.abc import Iterator


        class Node:
            def __init__(self, value: int, next: Node | None) -> None:
                self.value = value
                self.next = next


        def total(node: Node | None) -> int:
            match node:
                case Node(value=v, next=None):
                    return v
                case Node(value=v, next=Node(value=w, next=rest)):
                    return v + w + total(rest)
                case Node(value=v, next=rest):
                    return v
                case None:
                    return 0


        print(total(Node(1, Node(2, Node(3, None)))))
        print(total(None))


        class Tree:
            __match_args__ = ("left", "value", "right")

            def __init__(self, left: Tree | None, value: int, right: Tree | None) -> None:
                self.left, self.value = left, value
                self.right = right

            def total(self) -> int:
                match self:
                    case Tree(None, v, None):
                        return v
                    case Tree(Tree() as l, v, Tree() as r):
                        return l.total() + v + r.total()
                    case Tree(Tree() as only, v) | Tree(_, v, Tree() as only):
                        return only.total() + v
                return -1

            def walk(self) -> Iterator[int]:
                match self:
                    case Tree(left, v, right):
                        if left is not None:
                            yield from left.walk()
                        yield v
                        if right is not None:
                            yield from right.walk()


        tree = Tree(Tree(None, 1, None), 2, Tree(None, 3, Tree(None, 4, None)))
        print(tree.total(), [v for v in tree.walk()])


        match tree:
            case Tree(value=outer, left=Tree(value=inner)):
                pass


        def show() -> None:
            print(outer, inner)


        show()
    "#});
}

#[test]
fn attributes_that_objects_lack() {
    differential::compare(indoc! {r#"
        from __future__ import annotations


        class Lazy:
            x: int

            def fill(self) -> None:
                self.x = 5


        lazy = Lazy()
        for _ in range(2):
            match lazy:
                case Lazy(x=5):
                    print("five")
                case Lazy(x=x) if x > 100:
                    print("big")
                case Lazy():
                    print("unset")
            lazy.fill()


        class Gone:
            def __init__(self) -> None:
                self.x = 1
                self.y = 2.5


        gone = Gone()
        for _ in range(2):
            match gone:
                case Gone(x=int(), y=float(z)) if z > 0:
                    print("has", z)
                case _:
                    print("gone")
            if hash("a") == hash("a"):
                try:
                    del gone.x
                except AttributeError:
                    print("already")


        class Late:
            value: int | None

            def __init__(self) -> None:
                if hash("a") == 0:
                    self.value = 1


        match Late():
            case Late(value=None | 1):
                print("set")
            case Late(value=_) if hash("a") != 0:
                print("any")
            case Late():
                print("unset")
    "#});
}

#[test]
fn attributes_that_only_subclasses_have() {
    differential::compare(indoc! {r#"
        from __future__ import annotations


        class Shape:
            pass


        class Circle(Shape):
            def __init__(self) -> None:
                self.size = 1


        class Disc(Circle):
            pass


        class Line(Shape):
            pass


        class Named(Shape):
            size = "large"


        def size(shape: Shape) -> str:
            match shape:
                case Shape(size=1):
                    return "one"
                case Shape(size="small" | "large"):
                    return "text"
                case _:
                    return "none"


        print([size(shape) for shape in (Shape(), Circle(), Disc(), Line(), Named())])


        class Tagged:
            tag: int


        class First(Tagged):
            def __init__(self) -> None:
                self.tag = 1


        class Second(Tagged):
            tag = 5


        def tag(tagged: Tagged) -> str:
            match tagged:
                case Tagged(tag=1):
                    return "first"
                case Tagged(tag=5):
                    return "second"
                case _:
                    return "none"


        print(tag(Tagged()), tag(First()), tag(Second()))
    "#});
}

#[test]
fn reading_attributes_runs_properties() {
    differential::compare(indoc! {r#"
        from __future__ import annotations


        class Trace:
            def __init__(self, name: str) -> None:
                self.name = name

            @property
            def first(self) -> int:
                print("first", self.name)
                self.name = self.name + "!"
                return 1

            @property
            def second(self) -> int | None:
                print("second", self.name)
                return None if self.name == "a!" else 2


        for t in [Trace("a"), Trace("b")]:
            match t:
                case Trace(first=2, second=_):
                    print("no")
                case Trace(second=2, first=1, name=n):
                    print("yes", n)
                case Trace(second=None, name=n):
                    print("none", n)
                case _:
                    print("other", t.name)


        class Temp:
            def __init__(self, degrees: float) -> None:
                self.degrees = degrees

            @property
            def state(self) -> str:
                if self.degrees > 100:
                    raise ValueError("too hot")
                if self.degrees < 0:
                    raise AttributeError("frozen")
                return "warm"


        def look(t: Temp) -> str:
            seen = "start"
            try:
                seen = "try"
                match t:
                    case Temp(degrees=d, state="warm" as s):
                        seen = s
                    case Temp(degrees=float(d) | int(d)):
                        seen = f"cold {d}"
            except ValueError as error:
                return f"{seen} {error}"
            finally:
                print("done")
            return seen


        print(look(Temp(20.5)), look(Temp(-1)), look(Temp(101)))
    "#});
}

#[test]
fn inherited_match_args() {
    differential::compare(indoc! {r#"
        from __future__ import annotations


        class Empty:
            __match_args__ = ()


        class A:
            __match_args__ = ("a",)

            def __init__(self, a: int) -> None:
                self.a = a


        class B:
            __match_args__ = ("b", "a")
            b = "class b"


        class AB(A, B):
            level = 0


        class BA(B, A):
            def __init__(self) -> None:
                super().__init__(5)
                self.b = "own b"

            def peers(self, other: A) -> str:
                match other:
                    case BA(b, a):
                        return f"peer {b} {a}"
                    case A(a):
                        return f"a {a}"

            @classmethod
            def check(cls, other: A) -> bool:
                match other:
                    case cls():
                        return True
                return False


        match Empty():
            case Empty():
                print("empty")

        for v in [AB(1), BA(), A(3)]:
            match v:
                case AB(a, level=0):
                    print("ab", a)
                case BA(b, a):
                    print("ba", b, a)
                case B():
                    print("b")
                case A(a):
                    print("a", a)
        print(BA().peers(BA()), BA().peers(AB(2)), BA.check(BA()), BA.check(AB(1)))
    "#});
}

#[test]
fn attributes_that_hold_containers_and_functions() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class Held:
            def __init__(self, f: Callable[[int], int]) -> None:
                self.f = f
                self.count: int | None = None


        def double(x: int) -> int:
            return x * 2


        match Held(double):
            case Held(f=g, count=None):
                print(g(4))


        class Boxed:
            def __init__(self, items: list[int], flag: bool, data: bytes) -> None:
                self.items = items
                self.flag = flag
                self.data = data


        def unpack(b: Boxed) -> int:
            match b:
                case Boxed(items=[], flag=True):
                    return 0
                case Boxed(items=[x, *rest], flag=False, data=b"z"):
                    rest.append(1)
                    return x + len(rest)
                case Boxed(items=items) as whole:
                    items.append(5)
                    return len(whole.items)


        box = Boxed([1, 2], False, b"z")
        print(unpack(Boxed([], True, b"")), unpack(box), box.items)
        box.data = b"q"
        print(unpack(box), box.items)
    "#});
}

#[test]
fn classes_of_other_modules() {
    differential::compare([
        (
            "input.py",
            indoc! {r#"
                import shapes
                from shapes import Circle, Shape


                def size(shape: Circle | shapes.Square) -> float:
                    match shape:
                        case Circle(r):
                            return r
                        case shapes.Square(side=s):
                            return s


                print(size(Circle(1.5)), size(shapes.Square(3)))


                def area(shape: Shape) -> str:
                    match shape:
                        case Circle(area=a, radius=1.5):
                            return f"small {a}"
                        case Circle(area=a):
                            return f"circle {a}"
                        case shapes.Square(1 | 2 as s, "square" as t) | shapes.Square(s, tag="big" as t):
                            return f"square {s} {t}"
                        case Shape(tag=t):
                            return t


                print(area(Circle(1.5)), area(Circle(2.5)), area(shapes.Square(2)), area(shapes.Square(9)))
                big = shapes.Square(30)
                big.tag = "big"
                print(area(big), area(Shape("plain")))
            "#},
        ),
        (
            "shapes.py",
            indoc! {r#"
                class Shape:
                    def __init__(self, tag: str) -> None:
                        self.tag = tag


                class Circle(Shape):
                    __match_args__ = ("radius",)

                    def __init__(self, radius: float) -> None:
                        super().__init__("circle")
                        self.radius = radius

                    @property
                    def area(self) -> float:
                        """Twice."""
                        return self.radius * 2 + len(self.tag)


                class Square(Shape):
                    __match_args__ = ("side", "tag")
                    __slots__ = ("side",)

                    def __init__(self, side: int) -> None:
                        super().__init__("square")
                        self.side = side
            "#},
        ),
    ]);
}

#[test]
fn classes_of_exceptions() {
    differential::compare(include_str!("../fixtures/exception_patterns.py"));
}

#[test]
fn rejects_what_patterns_cannot_read_from_exceptions() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Own(Exception):
            def __init__(self, n: int) -> None:
                self.n = n


        class File(OSError):
            pass


        def f(e: BaseException) -> int:
            match e:
                case ValueError("x"):
                    return 1
                case ValueError(code=1):
                    return 2
                case OSError(errno=2):
                    return 3
                case File(errno=2):
                    return 4
                case Own(3):
                    return 5
                case Own(with_traceback=_):
                    return 6
                case Own(code=_):
                    return 6
                case ExceptionGroup(code=1):
                    return 7
                case KeyboardInterrupt():
                    return 8
                case Own(__cause__=None):
                    return 9
                case KeyError(__cause__=None):
                    return 9
            return 0


        print(f(Own(1)))
    "#}), @"
    input.py:12:25: error[unsupported-syntax] positional pattern for a built-in exception is not supported
    input.py:14:30: error[unsupported-syntax] attribute `code` of a built-in exception is not supported yet
    input.py:16:28: error[unsupported-syntax] attribute `errno` of a built-in exception is not supported yet
    input.py:18:25: error[unsupported-syntax] attribute `errno` of a built-in exception is not supported yet
    input.py:20:18: error[invalid-match-pattern] Too many positional subpatterns for `<class 'Own'>`: expected 0, got 1
    input.py:22:33: error[unsupported-syntax] attribute `with_traceback` of a built-in exception is not supported yet
    input.py:24:23: error[unsupported-syntax] attribute `code`, which nothing sets, in a class pattern is not supported
    input.py:26:34: error[unsupported-syntax] attribute `code` of a built-in exception is not supported yet
    input.py:28:14: error[unsupported-syntax] class pattern for `KeyboardInterrupt` is not supported
    input.py:30:28: error[unsupported-syntax] attribute `__cause__` in a class pattern is not supported
    input.py:32:33: error[unsupported-syntax] attribute `__cause__` of a built-in exception is not supported yet
    ");
}

#[test]
fn rejects_unknown_classes_and_attributes() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from collections.abc import Callable, Iterable


        class Loose:
            __match_args__: tuple[str, str] = ("x", "y")
            y: int

            def fill(self) -> None:
                self.x = 1

            def method(self) -> int:
                return 1

            @property
            def computed(self) -> int:
                return self.method()


        class Twice:
            __match_args__ = ("x", "x")

            def __init__(self, early: bool) -> None:
                if early:
                    return
                self.x = 1


        def loose(value: Loose) -> None:
            match value:
                case Loose(1):
                    pass
                case Loose(y=1):
                    pass
                case Loose(method=1):
                    pass
                case Loose(__x=1):
                    pass
                case Loose(__class__=1):
                    pass
                case Loose(computed=1) | Loose(x=2):
                    pass
                case Loose(computed=n) if n > 1:
                    pass
                case Loose(computed=n):
                    pass


        def twice(value: Twice) -> None:
            match value:
                case Twice(1, 2):
                    pass
                case Twice(1, x=2):
                    pass
                case Twice(1, 2, 3):
                    pass
                case Twice(x=_):
                    pass


        def builtin(value: int | str) -> None:
            match value:
                case int(real=1):
                    pass
                case int(1, 2):
                    pass
                case Iterable():
                    pass
                case bytearray():
                    pass
                case Callable():
                    pass


        class Leaked:
            def __init__(self) -> None:
                show(self)
                self.x = 1


        def show(value: Leaked) -> None:
            match value:
                case Leaked(x=x):
                    print(x)
    "#}), @"
    input.py:30:14: error[unsupported-syntax] positional pattern for a class whose `__match_args__` is not an unannotated tuple of literal names is not supported
    input.py:32:22: error[unsupported-syntax] attribute `y`, which nothing sets, in a class pattern is not supported
    input.py:34:27: error[unsupported-syntax] method `method` in a class pattern is not supported yet
    input.py:36:24: error[unsupported-syntax] attribute `__x` in a class pattern is not supported
    input.py:38:30: error[unsupported-syntax] attribute `__class__` in a class pattern is not supported
    input.py:44:29: error[unsupported-syntax] class pattern without a guard that reads `computed`, which an object may lack, is not supported
    input.py:50:23: error[unsupported-syntax] class pattern that tests the attribute `x` twice is not supported
    input.py:52:25: error[unsupported-syntax] class pattern that tests the attribute `x` twice is not supported
    input.py:54:23: error[unsupported-syntax] class pattern that tests the attribute `x` twice is not supported
    input.py:54:26: error[invalid-match-pattern] Too many positional subpatterns for `<class 'Twice'>`: expected 2, got 3
    input.py:56:22: error[unsupported-syntax] class pattern without a guard that reads `x`, which an object may lack, is not supported
    input.py:62:18: error[unsupported-syntax] attribute `real` in a pattern of a built-in class is not supported yet
    input.py:64:21: error[invalid-match-pattern] Too many positional subpatterns for `<class 'int'>`: expected 1, got 2
    input.py:66:14: error[unsupported-class] `Iterable` is not a class that a class pattern supports
    input.py:68:14: error[unsupported-class] `bytearray` is not a class that a class pattern supports
    input.py:70:14: error[unsupported-class] `Callable` is not a class that a class pattern supports
    input.py:82:23: error[unsupported-syntax] class pattern without a guard that reads `x`, which an object may lack, is not supported
    ");
}

#[test]
fn rejects_covering_patterns_that_read_declared_attributes() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from __future__ import annotations

        from typing import Literal


        class Base:
            size: int
            kind: Literal[1]


        class Middle(Base):
            pass


        class Leaf(Middle):
            size = 5
            kind = 1


        def show(value: Base, middle: Middle) -> None:
            match value:
                case Base(size=x):
                    print("set", x)
                case _:
                    print("unset")
            match value:
                case Base(kind=1):
                    print("one")
                case _:
                    print("unset")
            match middle:
                case Middle(size=int()):
                    print("set")
                case _:
                    print("unset")


        show(Leaf(), Middle())
    "#}), @"
    input.py:22:24: error[unsupported-syntax] class pattern without a guard that reads `size`, which an object may lack, is not supported
    input.py:27:24: error[unsupported-syntax] class pattern without a guard that reads `kind`, which an object may lack, is not supported
    input.py:32:26: error[unsupported-syntax] class pattern without a guard that reads `size`, which an object may lack, is not supported
    ");
}

#[test]
fn rejects_covering_patterns_that_read_attributes_of_a_subclass() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from __future__ import annotations

        from typing import Final, Literal


        class Base:
            pass


        class Filled(Base):
            def fill(self) -> None:
                self.size = 1


        class Holder:
            def __init__(self) -> None:
                self.filled = Filled()


        class Flags:
            def fill(self) -> None:
                self.on: Literal[True] = True
                self.one: Literal[1] = 1
                self.pair: tuple[Literal[True], Literal[2]] = (True, 2)


        class Names:
            TRUE: Final = True
            PAIR: Final = (1, 2)


        def show(filled: Filled, holder: Holder) -> None:
            match filled:
                case Base(size=x):
                    print("set", x)
                case _:
                    print("unset")
            match holder:
                case Holder(filled=Base(size=_)):
                    print("set")
                case _:
                    print("unset")


        def flags(value: Flags) -> None:
            match value:
                case Flags(on=1):
                    print("set")
                case _:
                    print("unset")
            match value:
                case Flags(one=Names.TRUE):
                    print("set")
                case _:
                    print("unset")
            match value:
                case Flags(pair=Names.PAIR):
                    print("set")
                case _:
                    print("unset")


        show(Filled(), Holder())
        flags(Flags())
    "#}), @"
    input.py:34:24: error[unsupported-syntax] class pattern without a guard that reads `size`, which an object may lack, is not supported
    input.py:39:38: error[unsupported-syntax] class pattern without a guard that reads `size`, which an object may lack, is not supported
    input.py:47:23: error[unsupported-syntax] class pattern without a guard that reads `on`, which an object may lack, is not supported
    input.py:52:24: error[unsupported-syntax] class pattern without a guard that reads `one`, which an object may lack, is not supported
    input.py:57:25: error[unsupported-syntax] class pattern without a guard that reads `pair`, which an object may lack, is not supported
    ");
}

#[test]
fn reports_only_the_subject_that_has_no_native_type() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import SupportsInt


        def size(value: SupportsInt) -> str:
            match value:
                case int(n) if n > 5:
                    return f"big {n}"
            return "small"


        print(size(7))
    "#}), @"input.py:4:17: error[unsupported-type] `SupportsInt` has type SupportsInt");
}
