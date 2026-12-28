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
                    if self.left is None:
                        self.left = Tree(key)
                    else:
                        self.left.insert(key)
                elif self.right is None:
                    self.right = Tree(key)
                else:
                    self.right.insert(key)

            def walk(self, out: list[int]) -> None:
                if self.left:
                    self.left.walk(out)
                out.append(self.key)
                if self.right is not None:
                    self.right.walk(out)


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
                if self._late is None:
                    self._late = 42
                return self._late

            @property
            def ro(self) -> str:
                return "ro"

            @late.deleter
            def late(self) -> None:
                self._late = None

            def name(self) -> str:
                return self.maybe if self.maybe else "none"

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
fn comparisons_of_an_attribute_just_set() {
    differential::compare(indoc! {r#"
        LIMIT = 10
        IDLE = "idle"


        class Meter:
            def __init__(self, total: float) -> None:
                self.total = total
                self.low = 0.0
                self.high = 1.0
                self.last: int | None = None
                self.state: str | None = None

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
    differential::compare(indoc! {r#"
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
    "#});
}

#[test]
fn union_calls_and_dunders_dispatch_by_class() {
    differential::compare(indoc! {r#"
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

            def __call__(self, k: int) -> int:
                return k * self.x

            def get(self, k: int = 1) -> int:
                return k + self.x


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

            def __call__(self, k: int) -> int:
                return k + self.x

            def get(self, k: int = 2) -> int:
                return k * self.x


        def show(value: A | B) -> None:
            print(len(value), value[2], [v for v in value], 3 in value)
            print(value + 1, value < 5, -value, abs(value), int(value), value(4))
            print(value.get(), value.get(k=5))


        def main() -> None:
            show(A(3))
            show(B(4))


        main()
    "#});
}

#[test]
fn union_method_calls_bind_defaults_and_arguments() {
    differential::compare(indoc! {r#"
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
    "#});
}
