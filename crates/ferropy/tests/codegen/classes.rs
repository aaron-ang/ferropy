use indoc::indoc;

use crate::{
    differential::{self, assert_translation},
    support::Program,
};

#[test]
fn methods_and_accessors() {
    differential::compare(indoc! {r#"
        class Counter:
            """Counts."""

            total = 0
            __slots__ = ("count", "__hidden")

            def __init__(self, count: int = 1) -> None:
                self.count = count
                self.__hidden = "h"

            def bump(self, by: int = 1) -> "Counter":
                self.count += by
                Counter.total += by
                return self

            @property
            def double(self) -> int:
                return self.count * 2

            @double.setter
            def double(self, value: int) -> None:
                self.count = value // 2

            @staticmethod
            def add(a: int, b: int) -> int:
                return a + b

            @classmethod
            def make(cls, count: int) -> "Counter":
                return cls(count)

            def hidden(self) -> str:
                return self.__hidden


        def main() -> None:
            c = Counter()
            c.bump().bump(by=3)
            print(c.count, c.double, c.hidden(), Counter.total, c.total)
            c.double = 20
            print(c.count)
            c.double += 2
            print(c.count, Counter.add(1, 2), c.add(3, 4))
            d = Counter.make(5)
            print(d.count, d is c, d is not c, d is d, d == d, d != c)
            print(isinstance(d, Counter), Counter.bump(d, 2).count)


        main()
    "#});
}

#[test]
fn linked_objects() {
    differential::compare(indoc! {"
        class Tree:
            def __init__(self, key: int) -> None:
                self.key = key
                self.left: Tree | None = None
                self.right: Tree | None = None
                self.parent: Tree | None = None

            def insert(self, key: int) -> None:
                if key < self.key:
                    left = self.left
                    if left is None:
                        self.left = Tree(key)
                    else:
                        left.insert(key)
                else:
                    right = self.right
                    if right is None:
                        self.right = Tree(key)
                    else:
                        right.insert(key)

            def walk(self, out: list[int]) -> None:
                left = self.left
                if left:
                    left.walk(out)
                out.append(self.key)
                right = self.right
                if right is not None:
                    right.walk(out)


        t = Tree(5)
        for k in [3, 8, 1, 4, 9, 7]:
            t.insert(k)
        out: list[int] = []
        t.walk(out)
        print(out, t.parent)
    "});
}

#[test]
fn lists_in_attributes() {
    differential::compare(indoc! {r#"
        class Stack:
            def __init__(self) -> None:
                self.data: list[int] = []
                self.hits = {}
                self.pending = []
                self.running = True

            def push(self, v: int) -> None:
                self.data.append(v)
                self.data[-1] += 1
                self.data += [v]

            def step(self) -> None:
                if len(self.data) > 5:
                    self.running = False
                self.push(1)

            def loop(self) -> None:
                self.running = True
                while self.running:
                    self.step()

            @property
            def top(self) -> int:
                return self.data[-1]

            @classmethod
            def of(cls, *, n: int) -> "Stack":
                s = cls()
                for i in range(n):
                    s.push(i)
                return s

            @staticmethod
            def zero() -> int:
                return 0


        s = Stack.of(n=2)
        s.loop()
        print(s.data, s.top, s.running, s.zero(), Stack.zero())
    "#});
}

#[test]
fn evaluation_order() {
    differential::compare(indoc! {r#"
        class Order:
            def __init__(self, a: int, b: int) -> None:
                print("init", a, b)
                self.a = a
                self.b = b

            def get(self, tag: str) -> int:
                print("get", tag)
                return self.a


        def side(n: int) -> int:
            print("side", n)
            return n


        def obj(n: int) -> Order:
            print("obj", n)
            return Order(n, n)


        o = Order(b=side(1), a=side(2))
        obj(side(3)).a = side(4)
        obj(5).b += side(6)
        print(obj(7).get(str(side(8))))
        o.a, o.b = o.b, o.a
        print(o.a, o.b)
        for o.a in [1, 2]:
            pass
        print(o.a)
        lst = [o]
        lst[0].a = 99
        print(o.a, f"{o.a:>5} {o.b!r}")
        del lst[0].a
        try_ = 0
        objs = {"k": o}
        objs["k"].b = 1
        print(objs["k"].b)
    "#});
}

#[test]
fn instance_values_hide_class_values() {
    differential::compare(indoc! {r#"
        class Node:
            size = 3

            def __init__(self, name: str) -> None:
                self.name = name
                self.next: Node | None = None
                self.items: list[int] = []

            def link(self, other: "Node") -> None:
                self.next = other


        def length(node: Node | None) -> int:
            n = 0
            while node is not None:
                n += 1
                node = node.next
            return n


        a = Node("a")
        b = Node("b")
        a.link(b)
        print(length(a), a.size, Node.size)
        a.size = 9
        print(a.size, Node.size)
        Node.size = 4
        print(a.size, Node.size)
        del a.size
        print(a.size)
    "#});
}

#[test]
fn class_attributes_and_declarations() {
    differential::compare(indoc! {r#"
        class Empty:
            pass


        class A:
            limit: int = 10
            names = ["x"]
            double = limit * 2
            maybe: str | None = None
            declared: float

            def __init__(self) -> None:
                self.declared = 1
                self.count: int
                self._late: int | None = None

            @property
            def late(self) -> int:
                late = self._late
                if late is None:
                    late = 42
                    self._late = late
                return late

            @property
            def ro(self) -> str:
                return "ro"

            @late.deleter
            def late(self) -> None:
                self._late = None

            def name(self) -> str:
                maybe = self.maybe
                return maybe if maybe else "none"

            def rec(self, n: int) -> int:
                return 1 if n == 0 else n * self.rec(n - 1)


        e = Empty()
        print(isinstance(e, Empty), isinstance(e, A), isinstance(e, (int, Empty)))
        a = A()
        print(a.declared, a.limit, A.double, a.names, a.name())
        a.names.append("y")
        print(A.names, A().names)
        a.maybe = "set"
        print(a.name(), A.maybe)
        print(a.late, a._late, a.ro, a.rec(20))
        del a.late
        print(a._late)
        A.limit += 1
        a.limit += 5
        print(A.limit, a.limit)


        def f(a: A, x: int = A.limit) -> int:
            return a.limit + x


        print(f(a), f(a=a, x=1))
    "#});
}

#[test]
fn class_bodies_read_their_own_names() {
    differential::compare(indoc! {r#"
        class Limits:
            low: int
            low = 1
            high = low + 1
            names = sorted(["bb", "a"], key=lambda low: len(low))
            pairs = sorted([(1, 2), (2, 1)], key=lambda high: high[1])
            doubled = [low * 2 for low in [3, 4]]


        print(Limits.low, Limits.high, Limits.names, Limits.pairs, Limits.doubled)
    "#});
}

#[test]
fn unassigned_attribute_raises() {
    differential::compare_error(indoc! {"
        class Late:
            def set(self) -> None:
                self.value = 1


        late = Late()
        try_it = late.value
    "});
}

#[test]
fn deleted_attribute_raises() {
    differential::compare_error(indoc! {"
        class A:
            def __init__(self) -> None:
                self.x = 1


        a = A()
        del a.x
        deleted = True
        print(deleted)
        del a.x
    "});
}

#[test]
fn objects_in_containers() {
    differential::compare(indoc! {r#"
        class P:
            def __init__(self, x: int, y: int = 2, *, z: str = "z") -> None:
                self.x, self.y = x, y
                self.z = z

            def total(self) -> float:
                return self.x + self.y

            def pair(self) -> tuple[int, int]:
                return self.y, self.x


        p = P(1)
        q = P(y=5, x=6, z="q")
        ps = [p, q]
        print([i.total() for i in ps], p in ps)
        print(sorted(ps, key=lambda i: -i.x)[0].z, {i.z: i.x for i in ps})
        s = {p, q, p}
        print(len(s), p in s, q == p, hash(p) == hash(p))
        d = {p: 1, q: 2}
        print(d[p], d[q])
        t = (p, 1)
        print(t[0].x, t[1])
        for one in ps:
            one.x += 10
        print(p.x, q.x, p.pair())
        v: P | int = p if p.x > 3 else 7
        if isinstance(v, P):
            print("P", v.x)
        else:
            print("int", v)
        w: P | None = None
        print(w is None, w is p, p is not None, not p)


        def find(ps: list[P], x: int) -> P | None:
            for p in ps:
                if p.x == x:
                    return p
            return None


        found = find(ps, 16)
        print(found is q, found is not None and found.x == 16)
        other = find(ps, 99)
        if other is None:
            print("no")
    "#});
}

#[test]
fn methods_raise_and_handle_exceptions() {
    differential::compare(include_str!("../fixtures/object_exceptions.py"));
}

#[test]
fn an_exception_in_a_constructor_ends_the_program() {
    differential::compare_error(indoc! {r#"
        class Account:
            def __init__(self, balance: int) -> None:
                try:
                    if balance < 0:
                        raise ValueError("negative")
                    self.balance = balance
                finally:
                    print("checked", balance)

        print(Account(1).balance)
        Account(-1)
    "#});
}

#[test]
fn del_runs_around_try_clauses() {
    differential::compare(include_str!("../fixtures/object_cleanup.py"));
}

#[test]
fn last_reference_runs_del() {
    differential::compare(include_str!("../fixtures/object_finalizers.py"));
}

#[test]
fn containers_drop_objects_without_a_borrow() {
    differential::compare(indoc! {r#"
        class Log:
            lines: list[str] = []

            def __init__(self, name: str) -> None:
                self.name = name

            def __del__(self) -> None:
                Log.lines.append(self.name)
                print("drop", self.name, len(Log.lines))


        class Bag:
            def __init__(self) -> None:
                self.items: list[Log] = []
                self.table: dict[str, Log] = {}
                self.last: Log | None = None

            def put(self, name: str) -> None:
                self.items.append(Log(name))
                self.table[name] = self.items[-1]

            def replace(self, log: Log) -> None:
                self.last = log


        bag = Bag()
        bag.put("a")
        bag.put("b")
        print("two")
        bag.items = []
        print("cleared")
        bag.table["a"] = Log("a2")
        print("replaced")
        del bag.table["b"]
        print("deleted")
        bag.table = {}
        print("emptied")
        bag.replace(Log("x"))
        bag.replace(Log("y"))
        print("swapped")
        bag.last = None
        print(Log.lines)
    "#});
}

#[test]
fn del_can_keep_the_object_and_runs_once() {
    differential::compare(indoc! {r#"
        class Resurrect:
            kept: "list[Resurrect]" = []

            def __init__(self, n: int) -> None:
                self.n = n

            def __del__(self) -> None:
                print("del", self.n)
                Resurrect.kept.append(self)


        r = Resurrect(1)
        del r
        print(len(Resurrect.kept), Resurrect.kept[0].n)
        Resurrect.kept = []
        print("gone")
    "#});
}

#[test]
fn exceptions_in_del_are_ignored() {
    differential::compare(indoc! {r#"
        class Bad:
            def __del__(self) -> None:
                print("bad")
                print([1][5])


        b = Bad()
        del b
        print("continues")
    "#});
}

#[test]
fn attributes_through_calls_and_checks() {
    differential::compare(include_str!("../fixtures/object_attributes.py"));
}

#[test]
fn attributes_can_change_after_a_test() {
    differential::compare(include_str!("../fixtures/changing_attributes.py"));
}

#[test]
fn rejects_classes_and_functions_that_an_attribute_no_longer_holds() {
    let program = include_str!("../fixtures/stale_callables.py");
    insta::assert_snapshot!(differential::rejected(program), @"
    input.py:56:11: error[unsupported-operation] narrowing the attribute `cls`, which other code can change, without first storing it in a local variable is not supported
    input.py:62:11: error[unsupported-operation] narrowing the attribute `base`, which other code can change, without first storing it in a local variable is not supported
    input.py:68:25: error[unsupported-operation] narrowing the attribute `cls`, which other code can change, without first storing it in a local variable is not supported
    input.py:77:12: error[unsupported-operation] narrowing the attribute `error`, which other code can change, without first storing it in a local variable is not supported
    input.py:84:11: error[unsupported-operation] narrowing the attribute `function`, which other code can change, without first storing it in a local variable is not supported
    input.py:90:16: error[unsupported-operation] narrowing the attribute `function`, which other code can change, without first storing it in a local variable is not supported
    input.py:97:11: error[unsupported-operation] narrowing the attribute `item`, which other code can change, without first storing it in a local variable is not supported
    input.py:103:14: error[unsupported-operation] narrowing the attribute `item`, which other code can change, without first storing it in a local variable is not supported
    input.py:110:16: error[unsupported-operation] narrowing the attribute `item`, which other code can change, without first storing it in a local variable is not supported
    ");
}

#[test]
fn rejects_a_stale_function_that_returns_a_class_of_the_same_name() {
    let program = [
        (
            "input.py",
            indoc! {"
                from collections.abc import Callable

                import base


                class Item(base.Item):
                    extra = 1


                def make() -> Item:
                    return Item()


                class Slot:
                    def __init__(self) -> None:
                        self.make: Callable[[], base.Item] = base.make


                def change(slot: Slot) -> None:
                    slot.make = base.make


                slot = Slot()
                slot.make = make
                change(slot)
                print(slot.make().extra)
            "},
        ),
        (
            "base.py",
            indoc! {"
                class Item:
                    pass


                def make() -> Item:
                    return Item()
            "},
        ),
    ];
    insta::assert_snapshot!(differential::rejected(program), @"input.py:26:7: error[unsupported-operation] narrowing the attribute `make`, which other code can change, without first storing it in a local variable is not supported");
}

#[test]
fn attributes_give_classes_and_functions_of_their_declared_type() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        class Base:
            name = 'base'


        class Derived(Base):
            name = 'derived'


        class Slot:
            def __init__(self, function: Callable[[int], int]) -> None:
                self.base: type[Base] = Base
                self.function = function

            def change(self, function: Callable[[int], int]) -> None:
                self.function = function


        def change(slot: Slot) -> None:
            slot.base = Derived
            slot.function = abs


        def run(slot: Slot, function: Callable[[int], int]) -> None:
            slot.function = function
            change(slot)
            print(slot.base.name, slot.base().name, slot.function(-2))
            print(type(slot.base()).name)


        def double(number: int) -> int:
            return number * 2


        def triple(number: int) -> int:
            return number * 3


        def replaced(slot: Slot) -> None:
            slot.function = double
            slot.change(triple)
            function = slot.function
            print(function(2), slot.function(3))


        def sliced(numbers: list[int]) -> None:
            print(type(numbers[:1]).__name__)


        sliced([1, 2])
        run(Slot(double), triple)
        replaced(Slot(double))
    "});
}

#[test]
fn rejects_attributes_where_code_needs_the_type_a_test_or_an_assignment_gave() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Base:
            def __init__(self) -> None:
                self.number = 1


        class Derived(Base):
            pass


        class Slot:
            limit: int | None = None

            def __init__(self) -> None:
                self.value: int | str = 1
                self.next: Slot | None = None
                self.base = Base()
                self.items: list[int] | list[str] = [1]

            @property
            def flipped(self) -> int | str:
                self.change()
                return self.value

            def change(self) -> None:
                self.value = 'changed'
                self.next = None

            def add(self) -> int:
                self.value = 2
                self.change()
                return self.value


        class Other:
            def __init__(self) -> None:
                self.value: str | None = None


        def run(slot: Slot, either: Slot | Other, slots: list[Slot]) -> None:
            slot.value = 5
            slot.change()
            print(slot.value * 2)
            if slot.next is not None:
                slot.change()
                print(slot.next.value)
            if isinstance(slot.flipped, int):
                print(slot.flipped * 2)
            if isinstance(slots[0].value, int):
                slots[0].value += 1
            if isinstance(either.value, str):
                print(either.value + 'x')
            slot.base = Derived()
            derived: Derived = slot.base
            if Slot.limit is not None:
                print(Slot.limit + 1, derived.number)
            slot.items = [2]
            slot.change()
            print(slot.items[0] * 2)


        run(Slot(), Other(), [Slot()])
        print(Slot().add())
    "}), @"
    input.py:31:16: error[unsupported-operation] narrowing the attribute `value`, which other code can change, without first storing it in a local variable is not supported
    input.py:42:11: error[unsupported-operation] narrowing the attribute `value`, which other code can change, without first storing it in a local variable is not supported
    input.py:45:15: error[unsupported-operation] narrowing the attribute `next`, which other code can change, without first storing it in a local variable is not supported
    input.py:47:15: error[unsupported-operation] narrowing the attribute `flipped`, which other code can change, without first storing it in a local variable is not supported
    input.py:49:9: error[unsupported-operation] narrowing the attribute `value`, which other code can change, without first storing it in a local variable is not supported
    input.py:51:15: error[unsupported-operation] narrowing the attribute `value`, which other code can change, without first storing it in a local variable is not supported
    input.py:53:24: error[unsupported-operation] narrowing the attribute `base`, which other code can change, without first storing it in a local variable is not supported
    input.py:55:15: error[unsupported-operation] narrowing the attribute `limit`, which other code can change, without first storing it in a local variable is not supported
    input.py:58:11: error[unsupported-operation] narrowing the attribute `items`, which other code can change, without first storing it in a local variable is not supported
    ");
}

#[test]
fn comparisons_of_an_attribute_just_set() {
    differential::compare(indoc! {r#"
        LIMIT = 10
        IDLE = "idle"


        class Meter:
            def __init__(self, total: float) -> None:
                self.total = total
                self.low = 0.0
                self.high = 1.0
                self.last = 0
                self.state = ""

            def add(self, x: float) -> None:
                self.total += x
                self.low = min(self.low, x)
                self.high = max(self.high, x)

            def exceeds(self, xs: list[float], limit: float) -> bool:
                self.total = 0.0
                for x in xs:
                    self.add(x)
                if self.total > limit:
                    return True
                return False

            def equals(self, x: float) -> bool:
                self.total = 0.0
                if self.total == x:
                    return True
                return False

            def place(self, x: float) -> str:
                self.low = 0.0
                self.high = 1.0
                if x < self.low:
                    return "low"
                if self.high < x:
                    return "high"
                return "in"

            def enter(self, number: int, state: str) -> int:
                self.last = number
                self.state = state
                if self.last > LIMIT:
                    return 1
                if self.state == IDLE:
                    return 2
                return 0

            def best(self, number: int) -> int:
                best = 0
                self.last = number
                if self.last > best:
                    best = self.last
                return best


        meter = Meter(1.5)
        print(meter.exceeds([1.0, 2.5], 3.0), meter.exceeds([1.0], 3.0))
        print(meter.equals(0.0), meter.equals(2.0))
        print(meter.place(0.5), meter.place(2.0), meter.place(-1.0))
        print(meter.enter(11, "x"), meter.enter(1, "idle"), meter.enter(1, "z"))
        print(meter.best(4), meter.best(-1))
    "#});
}

#[test]
fn del_uses_the_container_that_drops_the_object() {
    differential::compare(indoc! {r#"
        class Spy:
            seen: "list[Spy]" = []

            def __init__(self, n: int, box: "list[Spy]", table: "dict[int, Spy]") -> None:
                self.n = n
                self.box = box
                self.table = table

            def __del__(self) -> None:
                print("del", self.n, len(self.box), len(self.table))
                if self.n == 1:
                    self.box.append(Spy(50, self.box, self.table))
                    self.table[9] = Spy(60, self.box, self.table)


        box: list[Spy] = []
        table: dict[int, Spy] = {}
        box.append(Spy(1, box, table))
        box.append(Spy(2, box, table))
        table[1] = Spy(3, box, table)
        box[0] = Spy(4, box, table)
        print("replaced", len(box), len(table))
        table[1] = Spy(5, box, table)
        print("table replaced")
        del box[1]
        print("del item")
        del box[0:2]
        print("sliced", len(box))
        box += [Spy(6, box, table)]
        last = box.pop()
        print("popped")
        del last
        print("dropped")
        del table[1]
        print("table popped")
        del table[9]
        print("table emptied")
    "#});
}

#[test]
fn del_after_an_exception() {
    differential::compare_error(indoc! {r#"
        class Raises:
            def __init__(self, n: int) -> None:
                self.n = n
                print([1][n])

            def __del__(self) -> None:
                print("partial", self.n)


        def use() -> None:
            ok = Raises(0)
            print("ok", ok.n)
            ok.n = 5
            Raises(3)


        class Attr:
            def __init__(self, d: Raises) -> None:
                self.d: Raises | None = d

            def clear(self) -> None:
                self.d = None
                print("cleared")


        at = Attr(Raises(0))
        at.clear()
        s = {Raises(0)}
        s.discard(s.pop())
        print("set")
        t = (Raises(0), 1)
        t = (None, 2)
        print("tuple")
        use()
    "#});
}

#[test]
fn class_bodies_and_isinstance() {
    differential::compare(include_str!("../fixtures/class_bodies.py"));
}

#[test]
fn classes_across_modules() {
    differential::compare([
        (
            "input.py",
            indoc! {"
                import shapes
                from shapes import Point as Pt, origin

                p = Pt(1, 2)
                q = shapes.Point(3, 4)
                shapes.Point.made += 5
                print(p.x, q.y, Pt.made, shapes.Point.made, origin.x, isinstance(p, shapes.Point))
                print(shapes.make(9).x, shapes.Point.unit().y, p.plus(q).x)
                print(shapes.origin is not p, origin is p)
            "},
        ),
        (
            "shapes.py",
            indoc! {r#"
                class Point:
                    made = 0

                    def __init__(self, x: int, y: int) -> None:
                        self.x = x
                        self.y = y
                        Point.made += 1

                    @classmethod
                    def unit(cls) -> "Point":
                        cls.made += 100
                        return cls(1, 1)

                    def plus(self, other: "Point") -> "Point":
                        return Point(self.x + other.x, self.y + other.y)


                origin = Point(0, 0)


                def make(x: int) -> Point:
                    return Point(x, x)
            "#},
        ),
    ]);
}

#[test]
fn attribute_reads_run_in_order() {
    differential::compare(include_str!("../fixtures/object_evaluation_order.py"));
}

#[test]
fn identity_reads_attributes_as_they_are() {
    differential::compare(indoc! {r#"
        class Node:
            def __init__(self) -> None:
                self.next: Node | None = None

            def clear(self) -> None:
                self.next = None

            def link(self, other: "Node") -> None:
                self.next = other
                print(self.next is other, self.next == other)
                self.clear()
                print(self.next is other, self.next == other)


        Node().link(Node())
    "#});
}

#[test]
fn set_methods_run_finalizers_after_they_change_the_set() {
    differential::compare(indoc! {r#"
        class Token:
            def __init__(self, n: int) -> None:
                self.n = n

            def __del__(self) -> None:
                print("del", self.n, len(tokens))


        tokens: set[Token] = set()


        def update(kept: Token) -> None:
            tokens.add(kept)
            tokens.symmetric_difference_update([Token(1)])
            tokens.symmetric_difference_update([token for token in tokens if token is not kept])
            print(len(tokens))
            tokens.add(Token(2))
            tokens.intersection_update([kept])
            print(len(tokens))


        def difference() -> None:
            tokens.add(Token(3))
            tokens.difference_update({token for token in tokens})
            tokens.add(Token(4))
            tokens.difference_update({Token(5)})
            print(len(tokens))


        update(Token(0))
        tokens.clear()
        difference()
        tokens.clear()
    "#});
}

#[test]
fn an_unused_default_runs_del_after_the_lookup() {
    differential::compare(indoc! {r#"
        class Default:
            def __del__(self) -> None:
                d["y"] = 2


        d: dict[str, int] = {"x": 1}
        d.get("x", Default())
        print(len(d))
    "#});
}

#[test]
fn keywords_that_init_rejects_leave_an_object_to_finalize() {
    differential::compare(indoc! {r#"
        class Point:
            def __init__(self, x: int) -> None:
                self.x = x

            def __del__(self) -> None:
                print("del")


        def build(keywords: dict[str, int]) -> None:
            try:
                point = Point(**keywords)
                print(point.x)
            except TypeError:
                print("rejected")


        build({})
        build({"y": 1})
        build({"x": 1})
    "#});
}

#[test]
fn methods_with_variadic_parameters_and_unpacking() {
    differential::compare(include_str!("../fixtures/object_arguments.py"));
}

#[test]
fn chained_and_named_assignments_of_objects() {
    differential::compare(include_str!("../fixtures/object_targets.py"));
}

#[test]
fn match_statements_on_attributes_and_objects() {
    differential::compare(include_str!("../fixtures/object_patterns.py"));
}

#[test]
fn methods_that_yield() {
    differential::compare(include_str!("../fixtures/object_generators.py"));
}

#[test]
fn generic_methods_and_functions_of_objects() {
    differential::compare_since("3.12", include_str!("../fixtures/object_generics.py"));
}

#[test]
fn global_and_nonlocal_objects() {
    differential::compare(include_str!("../fixtures/object_rebinding.py"));
}

#[test]
fn set_methods_keep_their_operands_until_they_finish() {
    differential::compare(indoc! {"
        class Add:
            def __del__(self) -> None:
                s.add(9)


        class Discard:
            def __del__(self) -> None:
                s.discard(1)


        s = {1, 2}
        s.intersection_update({1: Add()})
        print(sorted(s))
        s = {1, 2}
        s.intersection_update([Add()])
        print(sorted(s))
        s = {1, 2}
        s.symmetric_difference_update({9: Add()})
        print(sorted(s))
        s = {1, 2}
        s.update({1: Discard()}, [1])
        print(sorted(s))
        s = {1, 2, 9}
        s.difference_update({2: Add()}, [9])
        print(sorted(s))
        s = {1, 2}
        found = s.intersection({1: Discard(), 2: Discard()})
        print(sorted(found), sorted(s))
        s = {1, 2}
        found = s.symmetric_difference({5: Discard()})
        print(sorted(found), sorted(s))
    "});
}

#[test]
fn inherited_methods_and_properties() {
    differential::compare(include_str!("../fixtures/inherited_shapes.py"));
}

#[test]
fn inherited_accessors_and_finalizers() {
    differential::compare(include_str!("../fixtures/inherited_accounts.py"));
}

#[test]
fn a_method_keeps_the_object_that_super_passes_on() {
    differential::compare(indoc! {r#"
        class Base:
            def __del__(self) -> None:
                print("del")

            def take(self) -> None:
                self = self
                print("take")


        class Derived(Base):
            def run(self) -> None:
                super().take()
                print("after")


        Derived().run()
        print("end")
    "#});
}

#[test]
fn inherited_attributes_and_slots() {
    differential::compare(include_str!("../fixtures/inherited_attributes.py"));
}

#[test]
fn inherited_class_and_static_methods() {
    differential::compare(include_str!("../fixtures/inherited_class_methods.py"));
}

#[test]
fn overridden_methods_with_defaults() {
    differential::compare(include_str!("../fixtures/inherited_calls.py"));
}

#[test]
fn inherited_methods_with_variadic_parameters() {
    differential::compare(include_str!("../fixtures/inherited_arguments.py"));
}

#[test]
fn overriding_methods_collect_what_others_name() {
    differential::compare(include_str!("../fixtures/overridden_parameters.py"));
}

#[test]
fn targets_and_matches_with_objects_of_a_subclass() {
    differential::compare(include_str!("../fixtures/inherited_targets.py"));
}

#[test]
fn a_call_of_the_default_init_holds_its_object() {
    differential::compare(indoc! {r#"
        class D:
            def __del__(self) -> None:
                print("del D")


        def items(count: int) -> list[int]:
            print("items")
            return [1] * count


        D.__init__(D(), *items(0))
    "#});
}

#[test]
fn a_nested_function_rebinds_to_objects_of_several_classes() {
    differential::compare(indoc! {"
        class A:
            pass


        class B(A):
            pass


        def rebind() -> None:
            held: A | None = None
            other: A = B()

            def change(k: int) -> None:
                nonlocal held, other
                held = B()
                if k == 1:
                    held = A()
                    other = A()

            for k in range(2):
                change(k)
                seen = held
                print(isinstance(seen, B), isinstance(other, B))


        rebind()
    "});
}

#[test]
fn inherited_methods_that_yield_or_take_type_variables() {
    differential::compare(include_str!("../fixtures/inherited_generators.py"));
}

#[test]
fn several_base_classes() {
    differential::compare(include_str!("../fixtures/inherited_mixins.py"));
}

#[test]
fn super_follows_the_order_of_several_base_classes() {
    differential::compare(include_str!("../fixtures/inherited_diamonds.py"));
}

#[test]
fn initializers_forward_arguments_through_several_base_classes() {
    differential::compare(include_str!("../fixtures/inherited_forwarding.py"));
}

#[test]
fn methods_of_several_base_classes_yield_in_order() {
    differential::compare(include_str!("../fixtures/inherited_yields.py"));
}

#[test]
fn attributes_of_several_base_classes() {
    differential::compare(include_str!("../fixtures/inherited_siblings.py"));
}

#[test]
fn several_base_classes_across_modules() {
    differential::compare(Program::fixture("inherited_modules", "input.py"));
}

#[test]
fn inherited_attribute_never_assigned_raises() {
    differential::compare_error(indoc! {"
        class Base:
            size: int

            def read(self) -> int:
                return self.size


        class Filled(Base):
            size = 3


        class Empty(Base):
            pass


        def show(base: Base) -> None:
            print(base.read())


        show(Filled())
        show(Empty())
    "});
}

#[test]
fn inheritance_across_modules() {
    differential::compare([
        (
            "input.py",
            indoc! {r#"
                import animals
                from animals import Animal, chorus


                class Dog(Animal):
                    def sound(self) -> str:
                        return "woof " + super().sound()


                class Puppy(Dog):
                    def __init__(self) -> None:
                        super().__init__("puppy")


                class Cat(animals.Animal):
                    legs = 3


                print(chorus([Dog("dog"), Puppy(), Cat("cat"), Animal("any")]))
                print(animals.made(), Dog.legs, Cat.legs)
                print(Dog("dog").twice(), animals.first(Puppy()).twice())
            "#},
        ),
        (
            "animals.py",
            indoc! {r#"
                class Animal:
                    legs = 4
                    count = 0

                    def __init__(self, name: str) -> None:
                        self.name = name
                        Animal.count += 1

                    def sound(self) -> str:
                        return self.name + "?"

                    def twice(self) -> str:
                        return self.sound() + self.sound()


                def first(animal: Animal) -> Animal:
                    return animal


                def chorus(animals: list[Animal]) -> list[str]:
                    return [a.sound() + str(a.legs) for a in animals]


                def made() -> int:
                    return Animal.count
            "#},
        ),
    ]);
}

// An object of a class without subclasses is used through its own struct.
#[test]
fn calls_on_a_known_class_are_direct() {
    assert_translation!(indoc! {"
        class Base:
            def __init__(self) -> None:
                self.size = 1

            def grow(self) -> int:
                self.size += 1
                return self.size


        class Leaf(Base):
            pass


        def leaf(leaf: Leaf) -> int:
            return leaf.grow() + leaf.size


        def base(base: Base) -> int:
            return base.grow() + base.size


        leaf(Leaf())
        base(Leaf())
    "});
}

// A copied method reads the override's own type where ty saw the base's.
#[test]
fn overrides_that_narrow_a_type() {
    differential::compare(indoc! {"
        class A:
            def mix(self) -> int | str:
                return 1

            def maybe(self) -> int | None:
                return 2

            @property
            def items(self) -> list[int] | tuple[int, ...]:
                return (1,)

            def run(self) -> None:
                print(isinstance(self.mix(), str), self.mix() == 1, str(self.mix()))
                print(self.maybe() == 2, self.maybe() is None, self.items == [1])


        class B(A):
            def mix(self) -> str:
                return 'm'

            def maybe(self) -> int:
                return 3

            @property
            def items(self) -> list[int]:
                return [1]


        class C(A):
            def maybe(self) -> None:
                return None


        for a in [A(), B(), C()]:
            a.run()
    "});
}

#[test]
fn objects_convert_to_text_with_their_methods() {
    differential::compare(include_str!("../fixtures/object_text.py"));
}

#[test]
fn text_methods_are_inherited() {
    differential::compare(include_str!("../fixtures/inherited_text.py"));
}

#[test]
fn containers_format_objects_that_change_them() {
    differential::compare(include_str!("../fixtures/container_text.py"));
}

#[test]
fn text_methods_run_where_the_text_is_needed() {
    differential::compare(include_str!("../fixtures/text_effects.py"));
}

#[test]
fn objects_compare_and_hash_with_their_methods() {
    differential::compare(include_str!("../fixtures/object_equality.py"));
}

#[test]
fn comparisons_call_the_methods_that_python_calls() {
    differential::compare(include_str!("../fixtures/equality_calls.py"));
}

#[test]
fn set_operations_compare_elements_with_one_hash() {
    differential::compare(include_str!("../fixtures/equality_sets.py"));
}

#[test]
fn exceptions_compare_and_hash_with_their_methods() {
    differential::compare(include_str!("../fixtures/exception_equality.py"));
}

#[test]
fn patterns_functions_and_generators_compare_with_methods() {
    differential::compare(include_str!("../fixtures/equality_patterns.py"));
}

#[test]
fn comparisons_check_the_lengths_again_after_a_method() {
    differential::compare(include_str!("../fixtures/equality_shrinking.py"));
}

#[test]
fn comparisons_can_change_the_container() {
    differential::compare(include_str!("../fixtures/equality_mutation.py"));
}

#[test]
fn comparisons_can_change_what_an_operation_reads() {
    differential::compare(include_str!("../fixtures/equality_sources.py"));
}

#[test]
fn comparisons_can_end_a_recursion() {
    differential::compare(include_str!("../fixtures/equality_recursion.py"));
}

#[test]
fn comparisons_can_never_return() {
    differential::compare(indoc! {"
        from typing import NoReturn


        class A:
            def __eq__(self, other: object) -> NoReturn:
                raise ValueError('no')


        for value in ([A()], [1]):
            try:
                print(A() in value)
            except ValueError as error:
                print(error)
    "});
}

#[test]
fn comparisons_can_assign_the_operands() {
    differential::compare(include_str!("../fixtures/equality_effects.py"));
}

#[test]
fn hash_of_another_type_raises() {
    differential::compare_error(indoc! {"
        class Text:
            def __hash__(self) -> str:  # type: ignore
                return 'a'


        print({Text()})
    "});
}

// `print` has written the first argument when the second one raises.
#[test]
fn text_of_another_type_raises() {
    differential::compare_error(indoc! {r#"
        class Number:
            def __str__(self) -> int:  # type: ignore
                return 3


        class Maybe:
            def __repr__(self) -> str | None:  # type: ignore
                return None if len("a") else "x"


        class Nothing:
            def __repr__(self) -> None:  # type: ignore
                print("ran")


        for i in range(3):
            try:
                if i == 0:
                    print("one", Number(), "two")
                elif i == 1:
                    print("one", [Maybe()], "two")
                else:
                    print(f"{Nothing()}")
            except TypeError:
                print("TypeError")
        print(Number().__str__() + 1, Maybe().__repr__())
        print("last", Number())
    "#});
}

#[test]
fn final_and_override_run_nothing() {
    differential::compare_since(
        "3.12",
        indoc! {r#"
        from typing import final, override


        class Shape:
            def __init__(self, n: int = 1) -> None:
                self.n = n

            def area(self) -> int:
                return 0

            @staticmethod
            def unit() -> int:
                return 1

            @classmethod
            def make(cls) -> "Shape":
                return cls()

            @property
            def size(self) -> int:
                return 2

            @final
            def label(self) -> str:
                return "shape"


        @final
        class Square(Shape):
            @override
            def __init__(self, n: int = 3) -> None:
                self.n = n

            @override
            def area(self) -> int:
                return self.n * self.n

            @override
            @staticmethod
            def unit() -> int:
                return 3

            @final
            @classmethod
            def make(cls) -> "Square":
                return cls(4)

            @property
            @override
            def size(self) -> int:
                return 5


        s = Square.make()
        print(s.area(), Square.unit(), s.size, s.label(), Shape().label())
        print(Shape.make().area(), Shape.unit(), Square().n)
    "#},
    );
}

#[test]
fn rejects_decorators_that_run_on_methods_and_classes() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import TypeVar, final, override

        T = TypeVar("T")


        def wrap(item: T) -> T:
            return item


        @final
        @wrap
        class Point:
            x: int = 1


        class Base:
            def value(self) -> int:
                return 1


        class Cached(Base):
            @override
            @wrap
            def value(self) -> int:
                return 2
    "#}), @"input.py:11:1: error[unsupported-syntax] class decorator is not supported yet");
}

#[test]
fn class_methods_call_methods_with_instances_of_the_class() {
    differential::compare(indoc! {"
        from typing import Self


        class A:
            def m(self) -> int:
                return 1

            @classmethod
            def make(cls) -> Self:
                return cls()

            @classmethod
            def c(cls) -> int:
                o = cls()
                return cls.m(o) + cls.m(cls.make())

            @classmethod
            def d(cls, o: Self) -> int:
                return cls.m(o)


        class B(A):
            def m(self) -> int:
                return 2


        print(A.c(), B.c(), B.d(B()))
    "});
}

#[test]
fn methods_of_cls_without_overrides_take_objects_of_any_class() {
    differential::compare(indoc! {r#"
        class A:
            def __init__(self, n: int) -> None:
                self.n = n

            def m(self) -> int:
                return self.n

            @classmethod
            def c(cls, o: "A") -> int:
                return cls.m(o) + cls.m(B(10))


        class B(A):
            pass


        print(A.c(A(1)), B.c(A(2)), B.c(B(3)))
    "#});
}

#[test]
fn methods_of_cls_take_objects_that_a_test_narrowed() {
    differential::compare(indoc! {r"
        from typing import Self


        class A:
            def m(self) -> int:
                return 1

            @classmethod
            def truthy(cls, o: Self) -> int:
                if o:
                    return cls.m(o)
                return 0

            @classmethod
            def made(cls) -> int:
                o = cls()
                if isinstance(o, C):
                    return 10
                return cls.m(o)


        class B(A):
            def m(self) -> int:
                return 2


        class C(A):
            pass


        print(A.truthy(A()), B.truthy(B()))
        print(A.made(), B.made(), C.made())
    "});
}

#[test]
fn typing_decorators_in_a_class_that_binds_their_names_later() {
    differential::compare(indoc! {r"
        from typing import final


        class B:
            @final
            def m(self) -> int:
                return 1

            def final(self) -> int:
                return 2


        print(B().m(), B().final())
    "});
}

#[test]
fn rejects_methods_of_cls_with_objects_of_a_base_class() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class A:
            def m(self) -> int:
                return 1

            @classmethod
            def c(cls, o: "A") -> int:
                return cls.m(o)


        class B(A):
            def m(self) -> int:
                return 2


        print(B.c(A()))
    "#}), @"input.py:7:16: error[unsupported-syntax] calling `m` of `cls` without an object of type `Self` as the first argument is not supported");
}

#[test]
fn self_types_hold_objects_of_every_subclass() {
    differential::compare(include_str!("../fixtures/self_types.py"));
}

#[test]
fn self_joins_objects_of_a_subclass() {
    differential::compare(include_str!("../fixtures/self_unions.py"));
}

#[test]
fn methods_rebind_self_and_pass_it_to_functions() {
    differential::compare(include_str!("../fixtures/self_types_rebound.py"));
}

#[test]
fn rejects_calls_of_overrides_with_a_wider_self_type() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import Self

        class A:
            def __init__(self) -> None:
                self.next: Self | None = None

            def join(self, o: Self | None) -> None:
                self.next = o

            @property
            def tail(self) -> Self | None:
                return self.next

            @tail.setter
            def tail(self, o: Self) -> None:
                self.next = o

        class B(A):
            def join(self, o: Self | None) -> None:
                print("B")

            @property
            def tail(self) -> Self | None:
                return self.next

            @tail.setter
            def tail(self, o: Self) -> None:
                print("B")

        def link(a: A, b: A) -> None:
            a.join(b)
            a.tail = b

        link(A(), A())
        link(B(), B())
        B().join(B())
    "#}), @"
    input.py:31:12: error[unsupported-operation] code that can call `B.join` with a type that it does not accept is not supported
    input.py:32:5: error[unsupported-operation] code that can call `B.tail.setter` with a type that it does not accept is not supported
    ");
}

#[test]
fn rejects_a_call_through_a_base_with_another_kind_of_method() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class A:
            def f(self) -> int:
                return 1


        class B:
            @staticmethod
            def f() -> int:
                return 2


        class C(A, B):
            pass


        def call(b: B) -> int:
            return b.f()


        print(call(B()), call(C()))
    "}), @"
    input.py:12:7: error[unsupported-syntax] inheriting `f` from `A` and `B`, which define it differently, is not supported
    input.py:12:7: error[incompatible-method-override] Base classes for class `C` define method `f` incompatibly: `A.f` is incompatible with `B.f`
    ");
}

#[test]
fn union_attributes_read_write_and_delete() {
    differential::compare(indoc! {r#"
        class Plain:
            def __init__(self, x: int) -> None:
                self.x = x
                self.label = "plain"


        class Named:
            def __init__(self, x: int) -> None:
                self.raw = x

            @property
            def x(self) -> int:
                return self.raw * 10

            @x.setter
            def x(self, value: int) -> None:
                self.raw = value + 1


        class Text:
            def __init__(self, x: str) -> None:
                self.x = x


        def bump(value: Plain | Named) -> None:
            value.x += 1


        def show(value: Plain | Named | Text) -> str:
            return f"{value.x!r}"


        def main() -> None:
            plain = Plain(1)
            bump(plain)
            print(show(plain), plain.label)
            named = Named(2)
            bump(named)
            print(show(named))
            chosen: Plain | Named = Named(4)
            chosen.x = 9
            print(show(chosen))
            del plain.x
            text: Plain | Text = Text("t")
            print(show(text))
            del text.x
            try:
                print(show(text))
            except AttributeError:
                print("missing")
            values: list[Plain | Named] = [Plain(7), Named(8)]
            for value in values:
                value.x = value.x * 2
                print(show(value))


        main()
    "#});
}

#[test]
fn union_protocols_and_operators_dispatch_by_class() {
    differential::compare(indoc! {r"
        from collections.abc import Iterator


        class A:
            def __init__(self, x: int) -> None:
                self.x = x

            def __len__(self) -> int:
                return self.x

            def __getitem__(self, i: int) -> int:
                return i + self.x

            def __iter__(self) -> Iterator[int]:
                yield self.x

            def __contains__(self, item: int) -> bool:
                return item == self.x

            def __add__(self, other: int) -> int:
                return self.x + other

            def __lt__(self, other: int) -> bool:
                return self.x < other

            def __neg__(self) -> int:
                return -self.x

            def __abs__(self) -> int:
                return abs(self.x)

            def __int__(self) -> int:
                return self.x

            def __float__(self) -> float:
                return self.x / 2


        class B:
            def __init__(self, x: int) -> None:
                self.x = x * 2

            def __len__(self) -> int:
                return self.x

            def __getitem__(self, i: int) -> int:
                return i * self.x

            def __iter__(self) -> Iterator[int]:
                yield self.x + 1

            def __contains__(self, item: int) -> bool:
                return item == self.x + 1

            def __add__(self, other: int) -> int:
                return self.x - other

            def __lt__(self, other: int) -> bool:
                return self.x > other

            def __neg__(self) -> int:
                return self.x

            def __abs__(self) -> int:
                return -abs(self.x)

            def __int__(self) -> int:
                return -self.x

            def __float__(self) -> float:
                return -self.x / 4


        def show(value: A | B) -> None:
            print(len(value), value[2], [v for v in value], 3 in value)
            print(value + 1, value < 5, -value, abs(value), int(value), float(value))
            print(4 > value, value < 4)


        def main() -> None:
            show(A(3))
            show(B(4))


        main()
    "});
}

#[test]
fn union_method_calls_bind_defaults_and_arguments() {
    differential::compare(indoc! {r"
        from collections.abc import Iterator


        class A:
            def __init__(self, x: int) -> None:
                self.x = x

            def get(self, k: int = 1, *rest: int) -> int:
                return self.x * k + len(rest)

            def pair(self, first: int, second: int = 3) -> int:
                return first - second + self.x


        class B:
            def __init__(self, x: int) -> None:
                self.x = x * 10

            def get(self, k: int = 2, *rest: int) -> int:
                return self.x + k * 2

            def pair(self, left: int, second: int = 5) -> int:
                return left * second + self.x


        class Child(A):
            def get(self, k: int = 4, *rest: int) -> int:
                return -k + self.x


        class Counter:
            def __init__(self) -> None:
                self.seen = 0

            def __call__(self, k: int) -> int:
                self.seen += k
                return self.seen

            def __next__(self) -> int:
                self.seen += 1
                return self.seen


        def show(value: A | B) -> None:
            print(value.get(), value.get(3), value.get(k=6), value.get(2, 7, 8))
            print(value.pair(1), value.pair(1, second=9))
            args = [4, 5]
            print(value.get(*args))
            print(value.pair(*args))


        def show_child(value: A | Child) -> None:
            print(value.get(k=2), value.get())


        def order(value: A | B, log: list[int]) -> int:
            return value.get(len(log))


        def main() -> None:
            show(A(2))
            show(B(3))
            show_child(Child(5))
            show_child(A(1))
            values: list[A | B] = [A(1), B(2)]
            for item in values:
                print(item.get(item.x))
            log = [1, 2]
            print(order(A(7), log), order(B(1), [1, 2, 3]))


        main()
    "});
}

#[test]
fn union_method_call_dispatches_on_the_receiver_class() {
    assert_translation!(indoc! {"
        class Base:
            def grow(self, by: int = 1) -> int:
                return by


        class Two:
            def grow(self, by: int = 2) -> int:
                return by * 2


        def grow(value: Base | Two) -> int:
            return value.grow()


        grow(Base())
        grow(Two())
    "});
}

#[test]
fn union_iterators_identity_and_isinstance() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator


        class Once:
            def __init__(self) -> None:
                self.left = 2

            def __iter__(self) -> "Once":
                return self

            def __next__(self) -> int:
                self.left -= 1
                if self.left < 0:
                    raise StopIteration
                return self.left


        class Twice(Once):
            def __next__(self) -> int:
                self.left -= 2
                if self.left < 0:
                    raise StopIteration
                return self.left


        class Plain:
            pass


        def take(value: Once | Twice) -> str:
            out = []
            try:
                while True:
                    out.append(next(value))
            except StopIteration:
                return str(out)


        def same(left: Once | Twice, right: Once | Plain | None) -> str:
            return f"{left is right} {left is not right} {right is None}"


        def check(value: list[int] | Once) -> str:
            if isinstance(value, list):
                return f"list {value}"
            return "once"


        def main() -> None:
            print(take(Once()), take(Twice()))
            a = Once()
            print(same(a, a), same(a, Plain()), same(Twice(), None))
            print(check([1]), check(Once()))


        main()
    "#});
}

#[test]
fn union_method_calls_bind_per_class() {
    differential::compare(indoc! {r#"
        from typing import Callable, Iterator
        log: list[str] = []
        def n(s: str, i: int) -> int:
            log.append(s)
            return i
        def deco(f: Callable[..., int]) -> Callable[..., int]:
            return f
        class A:
            def f(self, a: int, b: int = 1) -> int: return a + b
        class B:
            @staticmethod
            def f(a: int, b: int = 2) -> str: return str(a + b)
        class C:
            @classmethod
            def f(cls, a: int, b: int = 3) -> int: return a * b
        def g(x: A | B | C) -> None:
            print(x.f(n("a", 1)), x.f(b=n("b", 5), a=n("c", 2)))
        for v in (A(), B(), C()):
            g(v)
        print(log)
        "#});
}

#[test]
fn union_decorated_and_held_methods() {
    differential::compare(indoc! {r"
        from typing import Callable
        def deco(f: Callable[..., int]) -> Callable[..., int]:
            return f
        class A:
            def f(self, a: int) -> int: return a
        class D:
            @deco
            def f(self, a: int) -> int: return a * 2
        class H:
            def __init__(self) -> None:
                self.f: Callable[[int], int] = lambda q: q * 3
        def g(x: A | D | H) -> int:
            return x.f(4)
        print(g(A()), g(D()), g(H()))
        "});
}

#[test]
fn union_identity_with_objects_and_none() {
    differential::compare(indoc! {r"
        class A:
            def __eq__(self, o: object) -> bool: return True
        class B: pass
        def s(x: A | B, y: A | B) -> bool: return x is y
        def t(x: A | B | None, y: A | B | None) -> bool: return x is not y
        def u(x: A | B, y: A) -> bool: return y is x
        a, b = A(), B()
        print(s(a, a), s(a, b), s(a, A()), t(a, None), t(None, None), u(a, a), u(b, a))
        "});
}

#[test]
fn union_method_calls_with_differing_parameters() {
    differential::compare(indoc! {r"
        class A:
            def f(self, x: int) -> int: return x
        class B:
            def f(self, x: int | str) -> str: return str(x)
        class C:
            def f(self, *xs: int) -> int: return len(xs)
        def g(v: A | B | C) -> None:
            print(v.f(True), v.f(3), v.f(*[4]))
        for v in (A(), B(), C()): g(v)
        "});
}

#[test]
fn union_item_access_dispatches_by_class() {
    differential::compare(indoc! {r#"
        from typing import Iterator
        class A:
            def __getitem__(self, i: int) -> int: return i
            def __setitem__(self, i: int, v: int) -> None: print("A", i, v)
            def __delitem__(self, i: int) -> None: print("dA", i)
            def __iter__(self) -> Iterator[int]:
                yield 1
            def __len__(self) -> int: return 0
            def __call__(self, x: int) -> int: return x
            def __contains__(self, x: object) -> bool: return x == 1
        class N:
            def __init__(self) -> None: self.i = 0
            def __iter__(self) -> "N": return self
            def __next__(self) -> str:
                self.i += 1
                if self.i > 2: raise StopIteration
                return "n"
        class B:
            def __getitem__(self, i: int) -> str: return "b"
            def __setitem__(self, i: int, v: int) -> None: print("B", i, v)
            def __delitem__(self, i: int) -> None: print("dB", i)
            def __iter__(self) -> N: return N()
            def __len__(self) -> int: return 2
            def __call__(self, x: int = 5, y: int = 6) -> int: return x + y
        def g(x: A | B) -> None:
            print(x[3], len(x), bool(x), 1 in x, "n" in x, x(1))
            x[1] = 2
            del x[4]
            for q in x: print(q)
            print([q for q in x], sorted([1 for _ in x]))
            if x: print("t")
            print(not x)
        g(A()); g(B())
        class P:
            def __getitem__(self, i: int) -> int: return i
            def __setitem__(self, i: int, v: int) -> None: print(i, v)
        class Q(P): pass
        class R:
            def __getitem__(self, i: int) -> int: return i * 2
            def __setitem__(self, i: int, v: int) -> None: print(i, v)
        def h(x: Q | R) -> None:
            x[2] += 5
        h(Q()); h(R())
        "#});
}

#[test]
fn union_inherited_attributes_and_finalizers() {
    differential::compare(indoc! {r#"
        class Base:
            def z(self) -> int: return 0
        class A(Base):
            n: int = 5
            def __init__(self) -> None: self.x = 1
            def __del__(self) -> None: print("del A")
        class B(Base):
            n: str = "s"
            def __init__(self) -> None: self._x = 2
            @property
            def x(self) -> int: return self._x
            @x.setter
            def x(self, v: int) -> None:
                print("set", v); self._x = v
            @x.deleter
            def x(self) -> None: print("deleted")
        def k() -> int:
            print("k"); return 9
        def g(v: A | B) -> None:
            print(v.x, v.n, v.z())
            v.x = k()
            v.x += 1
            print(v.x)
            del v.x
            try: print(v.x)
            except AttributeError: print("AE")
        def mk(i: int) -> A | B:
            print("mk")
            return A() if i else B()
        g(A()); g(B())
        mk(1).x = k()
        mk(0).x += k()
        def w(b: Base) -> None:
            if isinstance(b, (A, B)): print(b.x)
        w(A()); w(B())
        def o(v: A | B | None) -> int:
            if v is None: return -1
            return v.x
        print(o(None), o(A()))
        xs: list[A | B] = [A(), B()]
        print([q.x for q in xs], max(q.x for q in xs))
        "#});
}

#[test]
fn union_isinstance_prunes_impossible_members() {
    differential::compare(indoc! {r#"
        class A:
            def f(self) -> int: return 1
        def g(x: list[int] | A) -> int:
            if isinstance(x, list): return len(x)
            return x.f()
        print(g([1, 2]), g(A()))
        class V:
            def __init__(self, n: int) -> None: self.n = n
            def __add__(self, o: "V | W | int") -> int: return self.n
            def __radd__(self, o: int) -> int: return o + 100
            def __neg__(self) -> int: return -self.n
            def __lt__(self, o: "V | W") -> bool: return self.n < o.n
            def __abs__(self) -> int: return 1
            def __int__(self) -> int: return 7
            def __float__(self) -> float: return 1.5
            def __round__(self) -> int: return 3
            def __index__(self) -> int: return 1
        class W:
            def __init__(self, n: int) -> None: self.n = n
            def __add__(self, o: "V | W | int") -> str: return "w"
            def __radd__(self, o: int) -> str: return "r"
            def __neg__(self) -> str: return "neg"
            def __lt__(self, o: "V | W") -> bool: return self.n < o.n
            def __abs__(self) -> str: return "abs"
            def __int__(self) -> int: return 8
            def __float__(self) -> float: return 2.5
            def __round__(self) -> int: return 4
            def __index__(self) -> int: return 0
        def o(x: V | W, y: V | W) -> None:
            print(x + y, x + 1, 1 + x, -x, x < y, x < y < x, abs(x), int(x), float(x), round(x), [5, 6][x], [1] * x, complex(x))
            print(f"{x.n}", x == y, x != x, x in [y], hash(x) == hash(x))
        for a in (V(1), W(2)):
            for b in (V(1), W(2)): o(a, b)
        "#});
}

#[test]
fn union_generic_instances_dispatch_by_class() {
    differential::compare(indoc! {r#"
        from typing import Generic, TypeVar
        T = TypeVar("T")
        class Box(Generic[T]):
            def __init__(self, v: T) -> None: self.v = v
            def get(self) -> T: return self.v
        class M:
            def __init__(self, s: str) -> None: self.s = s
            def __enter__(self) -> str: print("in", self.s); return self.s
            def __exit__(self, a: object, b: object, c: object) -> bool: print("out"); return True
        class O(M):
            def __enter__(self) -> str: return "O"
        class K:
            def __enter__(self) -> int: return 3
            def __exit__(self, a: object, b: object, c: object) -> None: print("k")
        def g(b: Box[int] | Box[str]) -> None: print(b.get(), b.v)
        def h(b: Box[int] | M) -> None:
            if isinstance(b, M): print(b.s)
        def w(m: M | K) -> None:
            with m as v:
                print(v)
        g(Box(1)); g(Box("s")); h(M("q")); w(M("a")); w(O("a")); w(K())
        class It:
            def __init__(self) -> None: self.i = 0
            def __iter__(self) -> "It": return self
            def __next__(self) -> int: self.i += 1; return self.i
        class Jt:
            def __iter__(self) -> "Jt": return self
            def __next__(self) -> str: return "j"
        def n(x: It | Jt) -> None: print(next(x), next(x))
        n(It()); n(Jt())
        "#});
}

#[test]
fn union_method_calls_reach_overrides_of_a_member() {
    differential::compare(indoc! {r#"
        class A:
            def f(self, x: object, *, k: int = 1) -> str: return f"A{x}{k}"
        class A2(A):
            def f(self, x: object, *, k: int = 2) -> str: return f"A2{x}{k}"
        class B:
            def f(self, x: int, k: float = 1.5) -> str: return f"B{x + 1}{k}"
        class C:
            def f(self, x: int | str, **kw: int) -> str: return f"C{x}{kw}"
        def arg(n: int) -> int:
            print("arg", n); return n
        def go(v: A | B | C) -> None:
            print(v.f(arg(1), k=arg(2)), v.f(3))
            print(v.f(*[4]))
        go(A()); go(A2()); go(B()); go(C())
        def go2(v: C | B | A) -> str:
            return v.f(k=arg(7), x=arg(8))
        print(go2(A2()), go2(B()), go2(C()))
    "#});
}

#[test]
fn union_objects_are_released_and_aliased_like_objects() {
    differential::compare(indoc! {r#"
        class D:
            def __init__(self, n: str) -> None: self.n = n
            def __del__(self) -> None: print("del", self.n)
            def m(self) -> str: return "D" + self.n
        class E:
            def __init__(self, n: str) -> None:
                self.n = n
                self.peer: D | E | None = None
            def __del__(self) -> None: print("del E", self.n)
            def m(self) -> str: return "E" + self.n
        def mk(i: int) -> D | E:
            return D("t") if i == 0 else E("t")
        print(mk(0).m()); print("--"); print(mk(1).m(), mk(0).n); print("--")
        def main() -> None:
          x: D | E = D("one")
          x = E("two")
          print("reassigned")
          y = x
          y.n += "!"
          print(x.n)
          x.n = "three"
          print(x.n, y.n)
          del x
          print("end")
        main()
    "#});
}

#[test]
fn union_operators_with_type_variables() {
    differential::compare(indoc! {r#"
        from typing import TypeVar, Generic, Self
        T = TypeVar("T")
        N = TypeVar("N", bound=object)
        class A:
            def __init__(self, n: int) -> None: self.n = n
            def __add__(self, o: N) -> N: return o
            def __mul__(self, o: Self) -> int: return self.n * o.n
            def __lt__(self, o: T) -> bool: return self.n < 3
            def __contains__(self, o: T) -> bool: return True
        class B(Generic[T]):
            def __init__(self, v: T) -> None: self.v = v
            def __add__(self, o: T) -> T: return o
            def __lt__(self, o: object) -> bool: return False
            def __contains__(self, o: object) -> bool: return False
        class C:
            def __radd__(self, o: object) -> str: return "C.radd"
            def __neg__(self) -> int: return 1
        class D:
            def __radd__(self, o: T) -> T: return o
            def __neg__(self) -> str: return "neg"
        def add(x: A | B[int], y: int) -> int: return x + y
        def lt(x: A | B[int], y: A | B[int]) -> bool: return x < y
        def neg(x: C | D) -> int | str: return -x
        def radd(x: C | D) -> str: return "s" + x
        def has(x: A | B[int], y: int) -> bool: return y in x
        a, b = A(1), B(2)
        print(add(a, 5), add(b, 6), lt(a, b), lt(b, a), neg(C()), neg(D()), has(a, 1), has(b, 1))
        print(radd(D()))
    "#});
}

#[test]
fn union_iteration_unpacks_sorts_and_collects() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator
        class A:
            def __iter__(self) -> Iterator[int]:
                yield 1
                yield 2
        class B:
            def __init__(self) -> None: self.i = 0
            def __iter__(self) -> "B": return self
            def __next__(self) -> int:
                self.i += 1
                if self.i > 2: raise StopIteration
                return self.i * 10
        def un(x: A | B) -> int:
            p, q = x
            return p + q
        def st(x: A | B) -> list[int]:
            p, *q = x
            return q
        def lp(x: A | B) -> int:
            t = 0
            for v in x: t += v
            return t
        def so(x: A | B) -> list[int]: return sorted(x, reverse=True)
        def mx(x: A | B) -> int: return max(x)
        def sp(x: A | B) -> list[int]: return [0, *x]
        def co(x: A | B) -> list[int]: return [v + 1 for v in x]
        print(un(A()), un(B()), st(A()), st(B()), lp(A()), lp(B()))
        print(so(A()), so(B()), mx(A()), mx(B()), sp(A()), sp(B()), co(A()), co(B()))
    "#});
}

#[test]
fn union_ordering_indexes_and_iterators() {
    differential::compare(indoc! {r#"
        class A:
            def __init__(self, n: int) -> None: self.n = n
            def __lt__(self, o: "A | B") -> bool: return self.n < o.n
        class B:
            def __init__(self, n: int) -> None: self.n = n
            def __lt__(self, o: "A | B") -> bool: return self.n < o.n
        class R:
            def __init__(self, n: int) -> None: self.n = n
            def __index__(self) -> int: print("R", self.n); return self.n
            def __matmul__(self, o: int) -> int: return self.n + o
        class S:
            def __init__(self, n: int) -> None: self.n = n
            def __index__(self) -> int: print("S", self.n); return self.n
            def __matmul__(self, o: int) -> int: return self.n * o
        class I1:
            def __init__(self) -> None: self.i = 0
            def __iter__(self) -> "I1": return self
            def __next__(self) -> int:
                self.i += 1
                if self.i > 2: raise StopIteration
                return self.i
        class I2:
            def __init__(self) -> None: self.i = 0
            def __iter__(self) -> "I2": return self
            def __next__(self) -> str:
                self.i += 1
                if self.i > 2: raise StopIteration
                return str(self.i)
        class W:
            def __init__(self, b: bool) -> None: self.b = b
            def __iter__(self) -> I1 | I2: return I1() if self.b else I2()
        def srt(xs: list[A | B]) -> list[int]: return [x.n for x in sorted(xs)]
        def mxx(x: A | B, y: A | B) -> int: return max(x, y).n
        def ix(xs: list[int], i: R | S, j: R | S) -> None:
            xs[i] += 1
            print(xs[i], xs[i:j], xs[::i], xs[i] , i @ 4)
            print([0, 1, 2, 3, 4][j])
            for k in range(i, j): print(k)
        def w(x: W) -> None:
            for v in x: print(v)
            p, q = x
            print(p, q)
        def star(*xs: int) -> int: return xs[0] * 10 + xs[1]
        class G1:
            def __iter__(self) -> I1: return I1()
        class G2:
            def __iter__(self) -> I1: return I1()
        def sf(x: G1 | G2) -> int: return star(*x)
        def se(x: G1 | G2) -> int: return len(set(x))
        print(srt([A(3), B(1), A(2)]), mxx(A(1), B(4)))
        ix([1, 2, 3, 4], R(1), S(3)); ix([1, 2, 3, 4], S(1), S(2))
        w(W(True)); w(W(False)); print(sf(G1()), se(G2()))
    "#});
}

#[test]
fn union_identity_in_containers_chains_and_narrowed_names() {
    differential::compare(indoc! {r"
        class A: pass
        class B: pass
        def boxes(x: A | list[int], y: A | B) -> bool:
            if isinstance(x, A): return x is y
            return False
        def loops(xs: list[A | B], y: A | B) -> list[bool]:
            return [x is y for x in xs]
        def chain(x: A | B, y: A | B, z: A | B) -> bool: return x is y is z
        def mk(a: A) -> A | B: return a
        class H:
            def __init__(self, v: A | B) -> None: self.v = v
        a, b = A(), B()
        print(boxes(a, a), loops([a, b, A()], a), chain(a, a, a), chain(a, a, b), mk(a) is mk(a), H(a).v is H(a).v, H(b).v is not a)
        def nar(x: A | B, y: A | B) -> bool:
            if isinstance(x, B): return y is x
            return x is y
        print(nar(a, a), nar(b, b), nar(b, a))
    "});
}

#[test]
fn union_identity_after_narrowing() {
    differential::compare(indoc! {r"
        class A: pass
        class B: pass
        def g(x: A | B | list[int], y: A | B) -> bool:
            if isinstance(x, list): return False
            return x is y
        def h(x: A | B, y: A | B) -> bool:
            match x:
                case A(): return x is y
                case _: return y is x
        a, b = A(), B()
        print(g(a, a), g(b, a), g([1], a), h(a, a), h(b, b), h(b, a))
        def cond(c: bool) -> bool:
            x = a if c else b
            y = b if c else a
            return x is y
        print(cond(True))
    "});
}

#[test]
fn union_reads_a_held_function_before_the_arguments() {
    differential::compare(indoc! {r#"
        from typing import Callable
        class A:
            def f(self, q: int) -> int: return q
        class H:
            def __init__(self) -> None:
                self.f: Callable[[int], int] = lambda q: q * 3
        class D:
            def f(self, q: int) -> int: return -q
        def five(q: int) -> int: return q * 5
        def replace(h: H) -> int:
            h.f = five
            return 2
        def g(x: A | H | D, h: H) -> int: return x.f(replace(h))
        def star(x: A | H, h: H) -> int: return x.f(*[replace(h)])
        def argument() -> int:
            print("argument")
            return 1
        def missing(x: A | H) -> None:
            try:
                print(x.f(argument()))
            except AttributeError:
                print("missing")
        h = H()
        print(g(h, h), g(h, h), g(A(), h), g(D(), h))
        print(star(H(), h), star(A(), h))
        k = H()
        print(star(k, k), star(k, k))
        del k.f
        missing(k)
        missing(A())
        "#});
}

#[test]
fn rejects_a_union_method_argument_taken_as_different_iterables() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable, Iterable
        class A:
            def f(self, g: Callable[[int], int]) -> int: return g(1)
            def h(self, xs: Iterable[int]) -> int: return 1
        class B:
            def f(self, g: object) -> int: return 2
            def h(self, xs: list[int]) -> int: return len(xs)
        def twice(q: int) -> int: return q * 2
        def call(x: A | B) -> int: return x.f(twice)
        def items(x: A | B) -> int: return x.h([1, 2])
    "}), @"
    input.py:9:39: error[unsupported-operation] argument that methods named `f` take as different types is not supported
    input.py:10:40: error[unsupported-operation] argument that methods named `h` take as different types is not supported
    ");
}

#[test]
fn union_objects_convert_to_bytes_by_index_or_items() {
    differential::compare(indoc! {r"
        from collections.abc import Iterator
        class A:
            def __index__(self) -> int: return 2
            def __iter__(self) -> Iterator[int]:
                yield 65
        class B:
            def __index__(self) -> int: return 3
        class C:
            def __iter__(self) -> Iterator[int]:
                yield 66
        def f(x: A | B) -> bytes: return bytes(x)
        def g(x: A | C) -> bytes: return bytes(x)
        def h(x: B) -> bytes: return bytes(x)
        def i(x: C) -> bytes: return bytes(x)
        def j(x: A) -> bytes: return bytes(x)
        print(f(A()), f(B()), g(A()), g(C()), h(B()), i(C()), j(A()))
        def k(x: A | int) -> bytes: return bytes(x)
        print(k(A()), k(3))
    "});
}

#[test]
fn union_text_equality_truth_patterns_and_storage() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator
        class A:
            def __init__(self, n: int) -> None: self.n = n
            def __str__(self) -> str: return f"str-A{self.n}"
            def __repr__(self) -> str: return f"repr-A{self.n}"
            def __format__(self, spec: str) -> str: return f"fmt-A{spec}"
            def __hash__(self) -> int: return self.n
            def __eq__(self, o: object) -> bool: return isinstance(o, A) and self.n == o.n
            def __bool__(self) -> bool: return self.n > 1
            def __contains__(self, k: int) -> bool: return k == self.n
            def __iter__(self) -> Iterator[int]:
                for i in range(self.n): yield i
        class B:
            def __init__(self, n: int) -> None: self.n = n
            def __repr__(self) -> str: return f"repr-B{self.n}"
            def __len__(self) -> int: return self.n - 1
            def __iter__(self) -> Iterator[int]:
                yield self.n
            def __ne__(self, o: object) -> bool: return False
        class Sub(B):
            def __str__(self) -> str: return "sub"
        def text(x: A | B) -> None:
            print(x, str(x), repr(x), f"{x}", f"{x!r:>12}", f"{x!s}", [x], (x, 1), {1: x})
            print(f"{x:}")
        def test(x: A | B, y: A | B) -> None:
            print(x == y, x != y, x in [y], y in (x, x), {x: 1}.get(y), len({x, y}), hash(x) == hash(x))
            print(bool(x), not x, 1 if x else 2)
            if x and y: print("both")
            while x:
                print("w"); break
            assert x is x
        def match_it(x: A | B | int) -> str:
            match x:
                case A(n=1): return "A1"
                case A(): return "A"
                case Sub(): return "Sub"
                case B(n=n): return f"B{n}"
                case _: return "int"
        def conv(x: A | B) -> None:
            a = [*x]; t = (*x, 9); s = {*x}
            print(a, t, sorted(s), [i for i in x], {i: 1 for i in x})
        def ret(x: A | B, xs: list[A | B], d: dict[str, A | B]) -> A | B:
            xs.append(x); d["k"] = x
            y = xs[-1]
            z = d["k"]
            f = lambda: y
            print(y is z, f() is x, xs.index(x), xs.count(x))
            def inner() -> int: return x.n
            print(inner())
            return y if y.n else z
        def opt(x: A | B | None = None) -> str:
            if x is None: return "none"
            return str(x)
        def isin(x: A | B) -> None:
            if isinstance(x, A): print("A", x.n)
            elif isinstance(x, Sub): print("Sub", x)
            else: print("B", len(x))
        for v in (A(1), A(2), B(1), B(2), Sub(3)):
            text(v); test(v, v); test(v, A(2)); print(match_it(v)); conv(v); print(ret(v, [], {})); print(opt(v)); isin(v)
        print(opt(), match_it(3))
        g: A | B = A(5)
        g = B(6)
        print(g.n)
    "#});
}

#[test]
fn iterable_builtins_over_unions() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator


        class A:
            def __init__(self, n: int) -> None:
                self.n = n

            def __iter__(self) -> Iterator[int]:
                yield self.n
                yield self.n + 1

            def __reversed__(self) -> Iterator[int]:
                yield self.n + 1
                yield self.n


        class B:
            def __init__(self, n: int) -> None:
                self.n = n

            def __iter__(self) -> Iterator[int]:
                yield self.n

            def __reversed__(self) -> Iterator[int]:
                print("reversed B")
                yield self.n


        def show(x: A | B) -> None:
            print(list(x), tuple(x), sum(x), any(x), all(x), sum(x, 5))
            print(list(enumerate(x, 1)), list(zip(x, x)), list(map(str, x)))
            print(list(filter(None, x)), list(reversed(x)), min(x), sorted(x, reverse=True))
            print([i for i in reversed(x)], list(map(lambda v: v + 1, x)))


        for v in (A(1), B(0), A(-1)):
            show(v)
    "#});
}

#[test]
fn reversed_unions_with_different_iterators() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator


        class Down:
            def __init__(self, n: int) -> None:
                self.n = n

            def __iter__(self) -> "Down":
                return self

            def __next__(self) -> int:
                if self.n == 0:
                    raise StopIteration
                self.n -= 1
                return self.n


        class Up:
            def __init__(self) -> None:
                self.n = 0

            def __iter__(self) -> "Up":
                return self

            def __next__(self) -> int:
                if self.n == 2:
                    raise StopIteration
                self.n += 1
                return self.n


        class A:
            def __reversed__(self) -> Down:
                return Down(3)


        class B:
            def __reversed__(self) -> Up:
                return Up()


        class G:
            def __reversed__(self) -> Iterator[int]:
                yield 1


        class H(G):
            def __reversed__(self) -> Iterator[int]:
                return Down(2)


        def show(x: A | B) -> None:
            r = reversed(x)
            print(next(r), list(r))


        def mixed(x: A | G) -> None:
            r = reversed(x)
            print(next(r), list(r))


        def family(x: G) -> None:
            print(list(reversed(x)))


        show(A())
        show(B())
        for x in (A(), G(), H()):
            mixed(x)
        family(G())
        family(H())
    "#});
}

#[test]
fn sum_and_lazy_builtins_over_items_of_unions() {
    differential::compare(indoc! {r#"
        class A:
            def __init__(self, n: int) -> None:
                self.n = n

            def __add__(self, other: "A | B") -> "A | B":
                return B(self.n + other.n)

            def __radd__(self, other: int) -> "A":
                return A(self.n + other)


        class B:
            def __init__(self, n: int) -> None:
                self.n = n

            def __add__(self, other: "A | B") -> "A | B":
                return A(self.n * other.n)

            def __radd__(self, other: int) -> "B":
                return B(self.n - other)


        def big(x: A | B) -> bool:
            return x.n > 1


        def total(xs: list[A | B]) -> None:
            t = sum(xs)
            print(t if isinstance(t, int) else t.n)
            s = sum(xs, A(10))
            print(s.n, isinstance(s, A))


        total([A(1), B(2), A(3)])
        total([B(4)])
        total([])
        print([x.n for x in filter(big, [A(1), B(2)])])
        print([x.n for x in map(lambda x: x, [A(1), B(2)])], [(i, x.n) for i, x in enumerate([A(1), B(2)])])
        print([(x.n, y.n) for x, y in zip([A(1), B(2)], [B(3), A(4)])], [x.n for x in reversed([A(1), B(2)])])
    "#});
}

#[test]
fn super_can_reach_a_class_method_that_names_its_class_as_the_keyword() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Root:
            @classmethod
            def make(cls, /, **kw: object) -> None:
                print("root", sorted(kw))


        class Left(Root):
            @classmethod
            def make(cls, /, **kw: object) -> None:
                super().make(cls=1)


        class Right(Root):
            @classmethod
            def make(cls, **kw: object) -> None:
                print("right", sorted(kw))


        class Both(Left, Right):
            pass


        Left.make()
        Both.make()
    "#}), @"input.py:9:9: error[unsupported-operation] inheriting `make` in class `Both`, which overrides what the method uses with other types, is not supported");
    differential::compare(indoc! {r#"
        class Root:
            @classmethod
            def make(cls, /, **kw: object) -> None:
                print("root", sorted(kw))


        class Left(Root):
            @classmethod
            def make(cls, /, **kw: object) -> None:
                super().make(cls=1)


        class Right(Root):
            @classmethod
            def make(cls, /, **kw: object) -> None:
                print("right", sorted(kw))


        class Both(Left, Right):
            pass


        Left.make()
        Both.make()
    "#});
}

#[test]
fn rejects_private_parameters_that_a_keyword_can_name() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Base:
            def __init_subclass__(cls, *, __tag: int = 0, **kw: int) -> None:
                print(__tag, kw)

            def run(self, __size: int = 0) -> None:
                print(__size)


        class Child(Base, _Base__tag=7):
            pass
    "}), @"
    input.py:2:35: error[unsupported-syntax] private parameter `__tag` that is not positional-only is not supported
    input.py:5:19: error[unsupported-syntax] private parameter `__size` that is not positional-only is not supported
    ");
    differential::compare(indoc! {"
        class Base:
            def run(self, __size: int, /, *__rest: int, **__named: int) -> None:
                print(__size, __rest, __named)


        Base().run(1, 2, _Base__size=3, __size=4)
    "});
}

#[test]
fn rejects_two_spellings_of_a_private_variable() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Base:
            def __init_subclass__(cls, __tag: int = 0, /) -> None:
                _Base__tag = 7
                print(__tag, _Base__tag)

            def run(self, *__rest: int) -> None:
                __size = 1

                def inner() -> None:
                    _Base__size = 7
                    print(__size, _Base__size)

                try:
                    inner()
                except ValueError as _Base__rest:
                    print(_Base__rest)


        class Child(Base):
            pass
    "}), @"
    input.py:1:7: error[unsupported-syntax] using both `__rest` and `_Base__rest` in a class is not supported
    input.py:1:7: error[unsupported-syntax] using both `__size` and `_Base__size` in a class is not supported
    input.py:1:7: error[unsupported-syntax] using both `__tag` and `_Base__tag` in a class is not supported
    input.py:9:13: error[unsupported-syntax] nested function is not supported yet
    ");
}

#[test]
fn stored_methods_and_classes_reject_a_keyword_that_names_their_receiver() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class A:
            def __init__(self, n: int = 0, /, *rest: int, **kw: int) -> None:
                print("init", n, rest, kw)

            @classmethod
            def make(cls, n: int, *rest: int, m: int = 2, **kw: int) -> None:
                print("made", n, rest, m, kw)

            @classmethod
            def free(cls, /, n: int = 1, **kw: int) -> None:
                print("free", n, kw)


        class B:
            def __init__(self, /, **kw: int) -> None:
                print("init", kw)


        def go(f: Callable[..., object], kw: dict[str, int]) -> None:
            f(1, 2, 3, m=4, x=5)
            f(7)
            f(7, **kw)


        def named(f: Callable[..., object], kw: dict[str, int]) -> None:
            f(**kw)
            f(self=1)
            f(cls=1)


        go(A, {"y": 1})
        go(A.make, {"y": 1})
        named(A.free, {"cls": 3, "n": 4})
        named(B, {"self": 3})


        def collides(f: Callable[..., object], name: str) -> None:
            try:
                f(**{"n": 1, name: 2})
            except TypeError:
                print("error")


        collides(A, "self")
        collides(A.make, "cls")
        collides(A.free, "cls")
        stored = A.make
        unpacked = {"n": 1, "cls": 2}
        try:
            stored(**unpacked)
        except TypeError:
            print("error")
    "#});
}

#[test]
fn rejects_a_slot_with_the_name_of_a_special_method() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Slots:
            __slots__ = ("__len__",)


        class Sized:
            def __len__(self) -> int:
                return 3


        class Child(Slots, Sized):
            pass


        print(len(Child()))
    "#}), @"input.py:2:5: error[unsupported-syntax] `__slots__` with the special name `__len__` is not supported");
}

#[test]
fn rejects_super_in_a_method_that_changes_its_first_parameter() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Base:
            def __init_subclass__(cls) -> None:
                cls = 3
                super().__init_subclass__()

            @classmethod
            def make(cls) -> None:
                print("base")

            def run(self) -> None:
                print("base")


        class Child(Base):
            @classmethod
            def make(cls) -> None:
                del cls
                super().make()

            def run(self) -> None:
                self = Child()
                super().run()
    "#}), @"
    input.py:4:9: error[unsupported-syntax] `super()` in a method that rebinds or deletes its first parameter is not supported
    input.py:18:9: error[unsupported-syntax] `super()` in a method that rebinds or deletes its first parameter is not supported
    input.py:22:9: error[unsupported-syntax] `super()` in a method that rebinds or deletes its first parameter is not supported
    ");
}

#[test]
fn rejects_super_in_a_method_that_binds_its_class_cell() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Base:
            def __init_subclass__(cls) -> None:
                __class__ = 1
                print(__class__)
                super().__init_subclass__()

            def __init__(self) -> None:
                __class__: int
                super().__init__()


        class Child(Base):
            pass
    "}), @"
    input.py:5:9: error[unsupported-syntax] `super()` in a method with a variable `__class__` is not supported
    input.py:9:9: error[unsupported-syntax] `super()` in a method with a variable `__class__` is not supported
    ");
}

// ty checks the call against the method of `Base`, which takes the keyword.
#[test]
fn rejects_a_keyword_that_names_the_first_parameter_of_an_override() {
    let program = indoc! {r#"
        class Base:
            def make(self, /, **kw: object) -> None:
                print("base", kw)

            @classmethod
            def build(cls, /, *items: object, **kw: object) -> None:
                print("base", items, kw)


        class Child(Base):
            def make(self, **kw: object) -> None:
                print("child", kw)

            @classmethod
            def build(cls, *items: object, **kw: object) -> None:
                print("child", items, kw)


        def run(x: Base) -> None:
            x.make(self=1)
            x.build(cls=1)
            x.make(cls=1)
            x.build(self=1)


        run(Child())
    "#};
    insta::assert_snapshot!(differential::rejected(program), @"
    input.py:20:5: error[unsupported-operation] a keyword that names the first parameter of an override of `Base.make` is not supported
    input.py:21:5: error[unsupported-operation] a keyword that names the first parameter of an override of `Base.build` is not supported
    ");
}

#[test]
fn an_override_whose_first_parameter_an_unpacked_keyword_names_raises() {
    differential::compare(indoc! {r#"
        class Base:
            def make(self, /, *items: object, **kw: object) -> None:
                print("base", items, sorted(kw))

            @classmethod
            def build(cls, /, **kw: object) -> None:
                print("build", sorted(kw))


        class Child(Base):
            def make(self, *items: object, **kw: object) -> None:
                print("child", items, sorted(kw))

            @classmethod
            def build(cls, **kw: object) -> None:
                print("child build", sorted(kw))


        def run(x: Base, names: dict[str, object]) -> None:
            try:
                x.make(**names)
            except TypeError:
                print("TypeError")
            try:
                x.build(**names)
            except TypeError:
                print("TypeError")


        for name in ["self", "cls", "other"]:
            run(Base(), {name: 1})
            run(Child(), {name: 1})
    "#});
}

#[test]
fn classes_defined_in_functions() {
    differential::compare(indoc! {r#"
        def trace_size(offset: int) -> int:
            print("body", offset)
            return offset + 3


        def outer(offset: int) -> int:
            print("before", offset)

            class Local:
                size = trace_size(offset)

                def __init__(self, v: int) -> None:
                    self.v = v

                def val(self, extra: int = offset) -> int:
                    return self.v + extra + self.size

                @classmethod
                def from_double(cls, v: int) -> "Local":
                    return cls(v * 2)

                @staticmethod
                def tag() -> int:
                    return 7

            make = Local
            kinds = [Local]
            a = make(2)
            b = Local.from_double(3)
            print("after", a.val(), b.val(1), Local.size, Local.tag(), len(kinds))
            return a.val() + b.val(1)


        print(outer(10))
        print(outer(20))
    "#});
}

#[test]
fn local_class_inheritance_and_returning_base() {
    differential::compare(indoc! {r"
        class Base:
            def value(self) -> int:
                return 0


        def make(n: int) -> Base:
            class Step(Base):
                def __init__(self, v: int) -> None:
                    self.v = v

                def value(self) -> int:
                    return super().value() + self.v

            class Double(Step):
                def value(self) -> int:
                    return super().value() * 2

            return Double(n)


        a = make(3)
        b = make(5)
        print(a.value(), b.value(), isinstance(a, Base))
    "});
}

#[test]
fn local_classes_with_same_name_and_nested_readers() {
    differential::compare(indoc! {r#"
        class Item:
            label = "module"


        def first() -> str:
            class Item:
                label = "first"

                def get(self) -> str:
                    return self.label

            def read() -> str:
                return Item().get()

            return read()


        def second() -> str:
            def inner() -> str:
                class Item:
                    label = "second"

                    def get(self) -> str:
                        return self.label

                return Item().get()

            return inner()


        print(Item.label, first(), second())
    "#});
}

#[test]
fn mixins_forward_init_arguments_through_super() {
    differential::compare(indoc! {r#"
        class Base:
            def __init__(self, x: int, y: str = "default", *, ratio: float = 1.5) -> None:
                self.order: list[str] = ["Base"]
                self.x = x
                self.y = y
                self.ratio = ratio


        class Tagged:
            def __init__(self, tag: str, *args: object, **kwargs: object) -> None:
                super().__init__(*args, **kwargs)
                self.tag = tag
                self.log: list[str] = ["Tagged"]


        class Counted:
            def __init__(self, *args: object, count: int = 0, **kwargs: object) -> None:
                super().__init__(*args, **kwargs)
                self.count = count


        class Item(Tagged, Counted, Base):
            pass


        a = Item("first", 10, "hi", count=3, ratio=2)
        print(a.tag, a.count, a.x, a.y, a.ratio, a.order)

        b = Item("second", 20)
        print(b.tag, b.count, b.x, b.y, b.ratio)

        # Direct instantiation of mixins reaches object.__init__.
        t = Tagged("alone")
        print(t.tag, t.log)
        for bad in [1]:
            try:
                Tagged("alone", bad)
            except TypeError:
                print("extra positional")
            try:
                Tagged("alone", unknown=bad)
            except TypeError:
                print("extra keyword")

        # Missing required and unexpected keyword arguments in a subclass raise TypeError.
        try:
            Item("missing")
        except TypeError:
            print("missing x")
        try:
            Item("extra", 1, nope=2)
        except TypeError:
            print("unexpected kw")
    "#});
}

#[test]
fn local_dataclass_and_exception_class() {
    differential::compare(indoc! {r"
        from dataclasses import dataclass


        def run(scale: int) -> int:
            @dataclass
            class Pair:
                a: int
                b: int = scale

                def total(self) -> int:
                    return self.a + self.b

            class LocalError(Exception):
                def __init__(self, code: int) -> None:
                    self.code = code

            p = Pair(4)
            try:
                raise LocalError(p.total())
            except LocalError as err:
                return err.code


        print(run(6))
        print(run(9))
    "});
}

#[test]
fn cooperative_mixins_consume_typed_init_parameters_in_mro_order() {
    differential::compare(indoc! {r#"
        class Left:
            def __init__(self, a: int, **kwargs: int | str) -> None:
                super().__init__(**kwargs)
                self.a = a


        class Right:
            def __init__(self, b: str, **kwargs: int | str) -> None:
                super().__init__(**kwargs)
                self.b = b


        class Both(Left, Right):
            pass


        class Swapped(Right, Left):
            pass


        x = Both(a=1, b="two")
        y = Swapped(b="three", a=4)
        print(x.a, x.b, y.a, y.b)


        class Pair:
            def __init__(self, first: int, second: str = "s") -> None:
                self.first = first
                self.second = second


        class Wrap:
            def __init__(self, *args: int, **kwargs: str) -> None:
                super().__init__(*args, **kwargs)
                self.wrapped = True


        class WrappedPair(Wrap, Pair):
            pass


        w = WrappedPair(7, second="ok")
        print(w.first, w.second, w.wrapped)


        class Root:
            def __init__(self, value: object) -> None:
                self.seen: list[str] = ["Root"]


        class Mid(Root):
            def __init__(self, value: object, label: str) -> None:
                super().__init__(value)
                self.label = label
                self.seen.append("Mid")


        class Target(Root):
            def __init__(self, value: int) -> None:
                super().__init__(value)
                self.value = value
                self.seen.append("Target")


        class Combined(Mid, Target):
            pass


        c = Combined(42, "ans")
        print(c.value, c.label, c.seen)
    "#});
}

#[test]
fn shared_family_methods_across_hierarchy() {
    differential::compare(indoc! {r#"
        from typing import Self


        class Base:
            TAG: str = "base"

            def __init__(self, x: int) -> None:
                self.x = x

            def bump(self, delta: int) -> int:
                self.x += delta
                return self.x

            def total(self, bonus: int) -> int:
                return self.bump(1) + bonus

            def same(self) -> Self:
                return self

            def tag(self) -> str:
                return self.TAG


        class Mid(Base):
            TAG: str = "mid"

            def via_super(self, delta: int) -> int:
                return super().bump(delta)


        class LeafA(Mid):
            def __init__(self, x: int, extra: int) -> None:
                super().__init__(x)
                self.extra = extra


        class LeafB(Mid):
            pass


        class Direct(Base):
            pass


        def use_base(obj: Base, n: int) -> int:
            return obj.total(n) + Base.bump(obj, 2)


        def use_mid(obj: Mid, n: int) -> int:
            return obj.total(n) + obj.via_super(3)


        a = LeafA(10, 99)
        b = LeafB(20)
        d = Direct(30)
        print(use_base(a, 5), use_base(b, 6), use_base(d, 7))
        print(use_mid(a, 1), use_mid(b, 2))
        print(a.total(4), Base.bump(b, 5), d.bump(6))
        bound = a.total
        unbound = Base.total
        print(bound(2), unbound(d, 3))
        print(a.same().extra, a.tag(), d.tag())
    "#});
}
