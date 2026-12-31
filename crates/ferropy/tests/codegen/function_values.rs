//! Functions that variables, containers and other functions hold.

use indoc::indoc;

use crate::differential::{self, assert_translation};

#[test]
fn containers_and_variables_hold_functions() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def add(a: int, b: int) -> int:
            return a + b


        def sub(a: int, b: int) -> int:
            return a - b


        table = [add, sub]
        print(table[0](1, 2), table[1](5, 3))
        ops = {"+": add, "-": sub}
        for k in ops:
            print(k, ops[k](7, 2))
        f = add
        print(f(3, 4), f == add, f == sub, f != sub)
        g: Callable[[int, int], int] = sub
        print(g(3, 4), g is None)
        g = add
        print(g(True, 4))
        pair = (add, "x")
        print(pair[0](1, 1), pair[1])
        s = {add, sub, add}
        print(len(s), add in s)
        print(len({add: 1, sub: 2}))


        def main() -> None:
            h = sub
            print(h(9, 1), [q(2, 3) for q in table])
            if h:
                print("true")


        main()
        print((add if len(ops) > 1 else sub)(10, 1))
    "#});
}

#[test]
fn stored_functions_take_and_return_every_kind_of_value() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def greet(name: str, end: str = "!", *rest: str, **kw: int) -> str:
            return name + end + str(len(rest)) + str(len(kw))


        h: Callable[[str], str] = greet
        print(h("a"))
        any_: Callable[..., str] = greet
        print(any_("a", "?"), any_("a", "?", "x", "y"))


        def acc(x: int, xs: list[int] = []) -> int:
            xs.append(x)
            return len(xs)


        k: Callable[[int], int] = acc
        print(k(1), k(1), acc(1))


        def pick(flag: bool) -> bool:
            return not flag


        p: Callable[[bool], bool] = pick
        r: bool = p(True)
        print(r)


        def opt(x: int | None) -> int | None:
            return x


        o: Callable[[int | None], int | None] = opt
        print(o(None), o(3))


        def say(s: str) -> None:
            print("say", s)


        handlers: dict[str, Callable[[str], None]] = {"say": say}
        handlers["say"]("yo")
        print(handlers["say"]("z"))


        def apply(f: Callable[[int], int], x: int) -> int:
            return f(x)


        tbl: list[Callable[[int], int]] = [lambda x: x + 1, abs]
        print(apply(tbl[0], 4), apply(tbl[1], -4), tbl[1](-9))
        for f in tbl:
            print(f(-3), f == abs)
    "#});
}

#[test]
fn functions_return_functions() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def adder(n: int) -> Callable[[int], int]:
            def inner(x: int) -> int:
                return x + n
            return inner


        def adder2(n: int) -> Callable[[int], int]:
            return lambda x: x + n


        def counter() -> Callable[[], int]:
            c = 0
            def tick() -> int:
                nonlocal c
                c += 1
                return c
            return tick


        a = adder(3)
        print(a(4), adder2(5)(6), adder(1)(1))
        t = counter(); u = counter()
        print(t(), t(), u(), t == u, t == t)


        def curry(f: Callable[[int, int], int]) -> Callable[[int], Callable[[int], int]]:
            return lambda x: lambda y: f(x, y)


        print(curry(lambda a, b: a * b)(6)(7))


        def compose(f: Callable[[int], int], g: Callable[[int], int]) -> Callable[[int], int]:
            def both(x: int) -> int:
                return f(g(x))
            return both


        print(compose(a, adder(10))(1))
        fs = [adder(i) for i in range(3)]
        print([f(10) for f in fs])


        def twice(f: Callable[[str], str]) -> Callable[[str], str]:
            return lambda s: f(f(s))


        print(twice(lambda s: s + "!")("hi"))
    "#});
}

#[test]
fn stored_lambdas_keep_the_variables_they_read() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def total(numbers: list[int]) -> int:
            result = 0
            for number in numbers:
                result += number
            return result


        def described(name: str, numbers: list[int]) -> tuple[Callable[[], str], str]:
            describe = lambda: name + str(len(numbers))
            numbers.append(1)
            return (describe, name + "?")


        pair = described("a", [])
        print(pair[0](), pair[0](), pair[1])


        def compose(f: Callable[[int], int], g: Callable[[int], int]) -> Callable[[int], int]:
            return lambda x: f(g(x))


        def curry(f: Callable[[int, int], int]) -> Callable[[int], Callable[[int], int]]:
            return lambda x: lambda y: f(x, y)


        def increment(x: int) -> int:
            return x + 1


        print(compose(increment, abs)(-5), curry(lambda a, b: a * b)(6)(7))
        summed: Callable[[list[int]], int] = total
        print(summed([1, 2]))
        halves: list[Callable[[float], float]] = [lambda v: v / 2]
        print(halves[0](3))
    "#});
}

#[test]
fn parameters_hold_functions() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def increment(x: int) -> int:
            return x + 1


        def default(f: Callable[[int], int] = increment) -> int:
            return f(2)


        def optional(f: Callable[[int], int] | None = None) -> int:
            return 0 if f is None else f(1)


        def rebound(f: Callable[[int], int], times: int) -> int:
            for _ in range(times):
                inner = f
                def wrapped(x: int, g: Callable[[int], int] = inner) -> int:
                    return g(x) + 1
                f = wrapped
            return f(0)


        def collected(*fs: Callable[[int], int], **named: Callable[[int], int]) -> int:
            return fs[0](1) + named["last"](2)


        def deleted(f: Callable[[int], int]) -> int:
            def called() -> int:
                return f(3)
            result = called()
            del f
            try:
                called()
            except NameError:
                print("unbound")
            return result


        print(default(), default(abs), default(lambda x: x))
        print(optional(), optional(increment), optional(lambda x: x + 9))
        print(rebound(abs, 5), collected(abs, last=increment), deleted(abs))
        table: dict[str, Callable[[int], int]] = {"a": increment}
        found = table.get("a")
        if found is not None:
            print(found(4), table.get("b") is None)
    "#});
}

#[test]
fn generators_call_function_parameters() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable, Iterator


        def mapped(f: Callable[[int], int], xs: list[int]) -> Iterator[int]:
            for x in xs:
                yield f(x)


        def double(x: int) -> int:
            return x * 2


        print([y for y in mapped(double, [1, 2])])
        print([y for y in mapped(lambda x: x - 1, [1, 2])])


        def lazy(f: Callable[[int], int], xs: list[int]) -> Iterator[int]:
            return (f(x) for x in xs)


        print([y for y in lazy(double, [4, 5])])


        def outer(f: Callable[[int], int]) -> list[int]:
            def gen() -> Iterator[int]:
                yield f(1)
                yield f(2)
            return [y for y in gen()]


        print(outer(double), outer(lambda q: q + 100))


        def filt(p: Callable[[str], bool], xs: list[str]) -> Iterator[str]:
            for x in xs:
                if p(x):
                    yield x


        print([z for z in filt(lambda s: len(s) > 1, ["a", "bb"])])
    "#});
}

#[test]
fn generators_reach_functions_through_nested_ones() {
    differential::compare(indoc! {r"
        from collections.abc import Callable, Iterator


        def sibling(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            def helper(x: int) -> int:
                return fn(x)
            def wrap(x: int) -> int:
                return helper(x) + 1
            g = (wrap(x) for x in xs)
            return sorted(g)


        def deeper(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            def inner(ys: list[int]) -> list[int]:
                g = (y + 1 for y in ys)
                h = (fn(y) for y in ys)
                print(sorted(g))
                return sorted(h)
            return inner(xs)


        def keyed(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            g = (max([x, -x], key=lambda y: fn(y)) for x in xs)
            return sorted(g)


        def later(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            g = (y for y in xs for z in [fn(y)])
            return sorted(g)


        def through(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            g = (y for y in (fn(x) for x in xs))
            return sorted(g)


        def within(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            def wrap(x: int) -> int:
                def call() -> int:
                    return fn(x)
                return call()
            g = (wrap(x) for x in xs)
            return sorted(g)


        def captured(f: Callable[[int], int]) -> None:
            def called() -> int:
                return f(2)
            def reached() -> Iterator[int]:
                yield called()
            for x in reached():
                print(x)


        def negated(x: int) -> int:
            return -x


        print(sibling(negated, [1, 2]), deeper(negated, [1, 2]), keyed(negated, [1, 2]))
        print(later(negated, [1, 2]), through(negated, [1, 2]), within(negated, [1, 2]))
        captured(negated)
    "});
}

// A `Callable[..., R]` annotation lets any arguments reach the function.
#[test]
fn stored_functions_check_their_arguments() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def one(x: int) -> int:
            return x + 1


        def named(x: int, *, scale: int) -> int:
            return x * scale


        def boom(x: int) -> int:
            if x == 0:
                raise ValueError("zero")
            return x


        fs: list[Callable[..., int]] = [one, named, boom]


        def attempt(f: Callable[..., int], count: int) -> None:
            try:
                if count == 0:
                    print(f())
                elif count == 1:
                    print(f(0))
                elif count == 2:
                    print(f(1, 2))
                else:
                    print(f("a"))
            except TypeError:
                print("TypeError")
            except ValueError as error:
                print(error)


        def missing(f: Callable[..., int]) -> None:
            try:
                print(f())
            except TypeError as error:
                print(error)


        for f in fs:
            for count in range(4):
                if not (f == boom and count == 3):
                    attempt(f, count)
        missing(one)
    "#});
}

// A `Callable[..., R]` annotation lets a `float` reach an `int` parameter, and
// CPython runs the body with it.
#[test]
fn stored_functions_reject_a_float_for_an_int() {
    differential::native_prints(
        indoc! {r#"
            from collections.abc import Callable


            def plain(n: int) -> str:
                match n:
                    case int():
                        return f"plain {n}"


            def optional(n: int | None) -> str:
                match n:
                    case None:
                        return "none"
                    case int():
                        return f"optional {n}"


            def default(n: int = True) -> str:
                match n:
                    case int():
                        return f"default {n}"


            def call(f: Callable[..., str]) -> None:
                print(f(1), f(True))
                try:
                    print(f(2.5))
                except TypeError as error:
                    print(error)


            for f in [plain, optional, default]:
                call(f)
            print(plain(True), optional(None), default())
        "#},
        "3.14",
        indoc! {"
            plain 1 plain True
            expected int, got float
            optional 1 optional True
            expected int, got float
            default 1 default True
            expected int, got float
            plain True none default True
        "},
    );
}

#[test]
fn unions_with_a_callable_take_callable_objects() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class Calls:
            def __call__(self) -> int:
                return 1


        class Inherits(Calls):
            pass


        def take(f: Callable[[], int] | str) -> str:
            if isinstance(f, str):
                return "str"
            return "callable"


        def one() -> int:
            return 1


        takes: list[Callable[[Callable[[], int] | str], str]] = [take]
        print(takes[0]("a"), takes[0](one))
        print(takes[0](Calls()), takes[0](Inherits()))
    "#});
}

// A call does not check the items of a container or a `Literal`. A value that
// does not match leads to code that ty proves unreachable, which CPython runs.
#[test]
fn values_outside_an_annotation_raise_in_unreachable_code() {
    differential::native_prints(
        indoc! {r#"
            from collections.abc import Callable
            from typing import Literal


            def exhausted(ns: list[int | str]) -> str:
                n = ns[0]
                match n:
                    case int():
                        return "int"
                    case str():
                        return "str"


            def skipped(ns: list[int | str]) -> str:
                n = ns[0]
                if isinstance(n, int):
                    print("int")
                elif isinstance(n, str):
                    print("str")
                else:
                    print("other")
                return "end"


            def chosen(ns: list[int | str]) -> str:
                n = ns[0]
                return "int" if isinstance(n, int) else "str" if isinstance(n, str) else "other"


            def tested(ns: list[int | str]) -> str:
                n = ns[0]
                if isinstance(n, int) or isinstance(n, str) or print("other"):
                    return "passed"
                return "failed"


            def caught(ns: list[int | str]) -> str:
                n = ns[0]
                try:
                    if isinstance(n, int):
                        return "int"
                    elif isinstance(n, str):
                        return "str"
                    else:
                        return "other"
                except TypeError:
                    return "caught"


            def literal(n: Literal["a", "b"]) -> str:
                if n == "a":
                    return "a"
                elif n == "b":
                    return "b"
                else:
                    return "other"


            def item(ns: list[int]) -> str:
                match ns[0]:
                    case int():
                        return "int"
                    case _:
                        return "other"


            def call(f: Callable[..., str]) -> None:
                try:
                    print(f([2.5]))
                except TypeError as error:
                    print(error)


            def call_others(text: Callable[..., str], items: Callable[..., str]) -> None:
                try:
                    print(text("z"))
                except TypeError as error:
                    print(error)
                try:
                    print(items([2.5]))
                except TypeError as error:
                    print(error)


            for f in [exhausted, skipped, chosen, tested, caught]:
                call(f)
            call_others(literal, item)
        "#},
        "3.14",
        indoc! {"
            a value does not match its annotation
            a value does not match its annotation
            a value does not match its annotation
            a value does not match its annotation
            caught
            a value does not match its annotation
            a value does not match its annotation
        "},
    );
}

#[test]
fn running_functions_outlive_their_last_reference() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def ident(x: int) -> int:
            return x


        kept: list[Callable[[int], int]] = []


        def make(n: int) -> Callable[[int], int]:
            big = "s" * n
            def run(x: int) -> int:
                kept.pop()
                return len(big) + x
            return run


        kept.append(ident)
        kept.append(make(5))
        print(kept[1](1), len(kept))


        def outer() -> int:
            step: list[Callable[[int], int]] = []
            tag = "tag" + str(1)
            def first(x: int) -> int:
                step[0] = ident
                return x + len(tag)
            step.append(first)
            a = step[0](1)
            return a * 100 + step[0](1)


        print(outer())


        def selfr() -> list[int]:
            tag = "abc" + str(2)
            f: Callable[[int], int] = ident
            def swap(x: int) -> int:
                nonlocal f
                f = ident
                return x + len(tag)
            f = swap
            out = [f(1)]
            out.append(f(1))
            return out


        print(selfr())
        d: dict[str, Callable[[], str]] = {}


        def close(name: str) -> Callable[[], str]:
            def go() -> str:
                del d[name]
                return name + "!"
            return go


        d["xyz"] = close("xyz")
        print(d["xyz"](), len(d))
    "#});
}

// Python reads the function before it evaluates the arguments, which can
// rebind the variable.
#[test]
fn calls_keep_the_function_they_read() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def same(x: int) -> int:
            return x


        def negated(x: int) -> int:
            return -x


        handler: Callable[[int], int] = same
        table: dict[str, Callable[[int], int]] = {}


        def swap() -> int:
            global handler
            handler = negated
            return 5


        def use() -> int:
            return handler(swap())


        def local() -> int:
            f: Callable[[int], int] = same

            def rebind() -> int:
                nonlocal f
                f = negated
                return 7

            return f(rebind()) * 10 + f(1)


        def factorial(n: int) -> int:
            return 1 if n < 2 else n * table["factorial"](n - 1)


        table["factorial"] = factorial
        print(use(), use(), local(), table["factorial"](20))
    "#});
}

#[test]
fn functions_cross_modules() {
    differential::compare([
        (
            "input.py",
            indoc! {r#"
                import handlers
                from handlers import base, handler, mapped, reg, table
                print(handler(1), handlers.handler(2), handlers.table["b"](3), handler == handlers.base)


                def dbl(x: int) -> int:
                    return x * 2


                reg("d", dbl)
                reg("l", lambda x: -x)
                for k, f in table.items():
                    print(k, f(10), f == dbl)
                print([y for y in mapped(dbl, [1, 2])], [y for y in mapped(handlers.base, [1, 2])], [y for y in mapped(lambda x: x * x, [3])])
                print({base: 1, dbl: 2}[dbl], len({base, base, handler}))
            "#},
        ),
        (
            "handlers.py",
            indoc! {r#"
                from collections.abc import Callable, Iterator


                def base(x: int) -> int:
                    return x + 1


                handler = base
                table: dict[str, Callable[[int], int]] = {"b": base}


                def reg(name: str, f: Callable[[int], int]) -> None:
                    table[name] = f


                def mapped(f: Callable[[int], int], xs: list[int]) -> Iterator[int]:
                    for x in xs:
                        yield f(x)
            "#},
        ),
    ]);
}

// Of the builtins that can be stored, only `str` takes no arguments.
#[test]
fn stored_builtins_check_the_number_of_arguments() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def kept(f: Callable[[], str]) -> str:
            fs = [f]
            return fs[0]()


        def borrowed(f: Callable[[], str]) -> str:
            return f()


        def text(f: Callable[..., str], count: int) -> None:
            try:
                if count == 0:
                    print([f()])
                else:
                    print([f(count)])
            except TypeError:
                print("TypeError")


        def number(f: Callable[..., int]) -> None:
            try:
                print(f())
            except TypeError:
                print("TypeError")


        print([str(), kept(str), borrowed(str)], str() == "")
        for count in range(2):
            text(str, count)
            text(repr, count)
        number(abs)
        number(hash)
        number(len)
    "#});
}

// The text of a function names it without the address that CPython shows.
#[test]
fn printing_a_function_names_it() {
    differential::native_prints(
        indoc! {r#"
            def f(x: int) -> int:
                return x


            def g() -> int:
                held = f
                print(held)
                print(f"{held} {held!r:>14} {held!a:.9} {held:}")
                print(str(held) == repr(held))
                return held(1)


            print(f, [f], abs)
            print(g())
        "#},
        "3.14",
        indoc! {"
            <function f> [<function f>] <function abs>
            <function f>
            <function f>   <function f> <function <function f>
            True
            1
        "},
    );
}

#[test]
fn objects_keep_functions_in_attributes() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def inc(x: int) -> int:
            return x + 1


        def dec(x: int) -> int:
            return x - 1


        class A:
            def __init__(self, f: Callable[[int], int]) -> None:
                self.f = f
                self.g: Callable[[int], int] | None = None
                self.fs: list[Callable[[int], int]] = [f]
                self.table: dict[str, Callable[[int], int]] = {"a": f}

            def held(self) -> Callable[[int], int] | None:
                return self.g

            def run(self, x: int) -> int:
                g = self.f
                return g(x)

            def swap(self) -> None:
                self.f, self.fs[0] = self.fs[0], self.f


        a = A(inc)
        h = a.f
        print(h(1), a.run(2), a.fs[0](3), a.table["a"](4), a.f == inc, a.f != inc, a.g is None)
        a.fs[0] = dec
        a.swap()
        print(a.run(5), a.fs[0](5))
        a.g = inc
        g = a.held()
        if g is not None:
            print(g(5))
        if a.held():
            print("set")
        del a.f
        try:
            k = a.f
            print(k(1))
        except AttributeError as error:
            print("gone", error)
        try:
            print(a.run(1))
        except AttributeError as error:
            print("gone", error)
    "#});
    differential::compare(indoc! {"
        from collections.abc import Callable


        def inc(x: int) -> int:
            return x + 1


        class A:
            f: Callable[[int], int] | None = None
            fs: tuple[Callable[[int], int], ...] = (inc, abs)

            def on(self, f: Callable[[int], int]) -> None:
                self.f = f

            def fire(self, x: int) -> int:
                f = self.f
                if f is None:
                    return 0
                return f(x)


        a = A()
        print(a.fire(1), A.f is None, a.fs[1](-3))
        a.on(inc)
        print(a.fire(1), A.f is None)
    "});
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class A:
            def __init__(self, f: Callable[[int], int]) -> None:
                self.f = f


        def inc(x: int) -> int:
            return x + 1


        a = A(inc)
        print(str(a.f)[:13], f"{a.f}"[:9], a.f != inc, not a.f, [a.f] == [inc])
        u: Callable[[int], int] | A = a.f
        print(isinstance(u, A))
        u = a
        print(isinstance(u, A))
        v: int | Callable[[int], int] = a.f
        print(isinstance(v, int))
    "#});
}

#[test]
fn callable_parameters_take_functions_from_attributes() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        def inc(x: int) -> int:
            return x + 1


        def dec(x: int) -> int:
            return x - 1


        def apply(f: Callable[[int], int]) -> int:
            return f(1)


        def many(*fs: Callable[[int], int]) -> list[int]:
            return [f(2) for f in fs]


        class Holder:
            shared: Callable[[int], int] = abs

            def __init__(self, f: Callable[[int], int]) -> None:
                self.f = f
                self.maybe: Callable[[int], int] | None = None

            @property
            def made(self) -> Callable[[int], int]:
                return lambda x: self.f_of(x) * 2

            def f_of(self, x: int) -> int:
                return apply(self.f) + x

            def through(self, f: Callable[[int], int]) -> int:
                return f(5)

            def held(self) -> Callable[[int], int] | None:
                return self.maybe


        h = Holder(inc)
        print(apply(h.f), apply(h.made), apply(Holder.shared), h.through(h.f))
        print(many(h.f, h.made), h.f_of(3))
        h.maybe = inc
        maybe = h.held()
        if maybe is not None:
            print(apply(maybe))
        h.f = dec
        print(apply(h.f), h.through(h.made))
    "});
}

#[test]
fn callable_parameters_take_unpacked_functions() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        def add(x: int) -> int:
            return x + 1


        def triple(x: int) -> int:
            return x * 3


        def call(f: Callable[[int], int]) -> int:
            return f(1)


        def apply(f: Callable[[int], int], x: int, *rest: int, y: int = 0) -> int:
            return f(x) + len(rest) + y


        def both(f: Callable[[int], int], g: Callable[[int], int]) -> int:
            return f(g(2))


        def forward(*fs: Callable[[int], int]) -> int:
            return call(*fs)


        class Holder:
            def __init__(self, f: Callable[[int], int]) -> None:
                self.f = f

            def apply(self, f: Callable[[int], int], x: int) -> int:
                return f(x)


        holder = Holder(triple)
        pair: tuple[Callable[[int], int], int] = (add, 5)
        print(call(*(add,)), call(*(holder.f,)))
        print(apply(*(holder.f, 3)), apply(*(add, 3, 4, 5), y=6), apply(*pair))
        print(both(*(add, triple)), both(add, *(triple,)))
        print(forward(add), forward(holder.f))
        print(holder.apply(*pair), Holder(*(add,)).apply(*(triple, 4)))
    "});
}

#[test]
fn calls_reach_functions_through_attributes() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def inc(x: int) -> int:
            return x + 1


        def neg(x: int) -> int:
            return -x


        class Button:
            def __init__(self, on: Callable[[int], int]) -> None:
                self.on = on
                self.maybe: Callable[[int], int] | None = None
                self.any: Callable[..., int] = inc
                self.make: Callable[[str], Callable[[str], str]] = lambda a: lambda b: a + b

            def click(self, x: int) -> int:
                return self.on(x) + self.on(self.on(x))

            def swap(self, x: int) -> int:
                self.on = neg
                return x

            def run(self) -> int:
                maybe = self.maybe
                if maybe is not None:
                    return maybe(5)
                return 0

            def ignore(self) -> None:
                self.on(1)

            @property
            def handler(self) -> Callable[[int], int]:
                print("get")
                return self.on


        class Sub(Button):
            def twice(self, x: int) -> int:
                return super().handler(x) + super().click(x)


        class Table:
            op: Callable[[int], int] = neg


        class Node:
            def __init__(self, n: int, visit: "Callable[[Node], int]") -> None:
                self.n = n
                self.visit = visit

            def go(self) -> int:
                return self.visit(self)


        b = Button(inc)
        print(b.click(1), b.on(3), b.any(4), b.make("x")("y"))
        print(b.on(b.swap(3)), b.on(3))
        print(b.run())
        b.maybe = inc
        b.ignore()
        print(b.run(), b.handler(2))
        s = Sub(inc)
        print(s.twice(1), [b, s][1].on(2), Table.op(4))
        print(Node(4, lambda node: node.n * 2).go())
        try:
            b.any()
        except TypeError:
            print("arity")
        try:
            Button(lambda x: 1 // x).on(0)
        except ZeroDivisionError:
            print("zero")
    "#});
}

#[test]
fn ordering_calls_functions_in_variables_and_attributes() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def neg(x: int) -> int:
            return -x


        class Order:
            def __init__(self, key: Callable[[int], int]) -> None:
                self.key = key
                self.pair: Callable[[str], tuple[int, str]] = lambda text: (len(text), text)
                self.plain = neg

            def sorted(self, xs: list[int]) -> list[int]:
                return sorted(xs, key=self.key)

            @property
            def chosen(self) -> Callable[[int], int]:
                return self.key


        class Again(Order):
            def __init__(self, order: Order) -> None:
                super().__init__(neg)
                self.other = order.key


        order = Order(lambda x: x % 3)
        xs = [5, 1, 3, 4]
        print(order.sorted(xs), max(xs, key=order.plain), min(xs, key=order.chosen))
        print(sorted(["bb", "a", "ab"], key=order.pair), sorted(xs, key=Again(order).other))
        key = order.key
        held: Callable[[int], int] = lambda x: x % 2
        xs.sort(key=held)
        print(xs, sorted(xs, key=key, reverse=True))


        class Maybe:
            def __init__(self, key: Callable[[int], int] | None = None) -> None:
                self.key = key

            def sorted(self, xs: list[int]) -> list[int]:
                key = self.key
                if key is None:
                    return sorted(xs)
                return sorted(xs, key=key)


        def largest(xs: list[int], key: None | Callable[[int], int] = None) -> int:
            if key is not None:
                return max(xs, key=key)
            return max(xs)


        print(Maybe().sorted(xs), Maybe(neg).sorted(xs), largest(xs), largest(xs, neg))
    "#});
}

#[test]
fn methods_take_and_return_functions() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def inc(x: int) -> int:
            return x + 1


        class A:
            def __init__(self, f: Callable[[int], int] = inc, g: Callable[[int], int] | None = None) -> None:
                self.f = f
                self.g = g

            def set(self, *fs: Callable[[int], int], **named: Callable[[int], int]) -> list[int]:
                out = [f(1) for f in fs]
                for f in named.values():
                    out.append(f(2))
                return out

            @staticmethod
            def each(f: Callable[[int], int], xs: list[int]) -> list[int]:
                return [f(x) for x in xs]

            @classmethod
            def make(cls, f: Callable[[int], int]) -> "A":
                return cls(f)

            @property
            def first(self) -> Callable[[int], int]:
                return self.f

            @first.setter
            def first(self, f: Callable[[int], int]) -> None:
                self.f = f


        a = A(g=abs)
        f, g = a.f, a.g
        print(f(1), g(-2) if g else 0, a.set(inc, abs, k=inc))
        print(A.each(lambda x: x * 3, [1, 2]), A.make(abs).set(abs))
        a.first = abs
        h = a.first
        print(h(-8))
    "#});
    differential::compare(indoc! {"
        from collections.abc import Callable, Iterator


        class A:
            def __init__(self, f: Callable[[int], int]) -> None:
                self.f = f

            def items(self, g: Callable[[int], int]) -> Iterator[int]:
                f = self.f
                for i in range(3):
                    yield g(f(i))


        for i in A(lambda x: x + 1).items(lambda x: x * 2):
            print(i)
    "});
}

#[test]
fn stored_functions_take_and_return_objects() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class Base:
            def __init__(self, x: int) -> None:
                self.x = x

            def name(self) -> str:
                return f"base{self.x}"


        class Sub(Base):
            def name(self) -> str:
                return f"sub{self.x}"


        def bump(b: Base) -> Base:
            b.x += 1
            return b


        def sub(x: int) -> Sub:
            return Sub(x)


        def maybe(x: int) -> Base | None:
            return Base(x) if x else None


        fs: list[Callable[[Base], Base]] = [bump, lambda b: Sub(b.x * 2)]
        b: Base = Base(1)
        for f in fs:
            b = f(b)
            print(b.name(), b.x)
        makers: dict[str, Callable[[int], Base]] = {"sub": sub, "base": lambda x: Base(x)}
        for key, make in makers.items():
            print(key, make(3).name())
        m: Callable[[int], Base | None] = maybe
        got = m(0)
        print(got is None)
        got = m(2)
        if got is not None:
            print(got.name())
        s = fs[0](Sub(5))
        print(s.name(), isinstance(s, Sub))
        same = Base(1)
        print(fs[0](same) is same)
        objs = sorted([Base(3), Sub(1)], key=lambda o: o.x)
        print([o.name() for o in objs])


        def apply(f: Callable[[Sub], Base]) -> str:
            g = f
            return g(Sub(7)).name()


        print(apply(bump))
    "#});
}

#[test]
fn stored_functions_take_and_return_optional_and_generic_objects() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class Node:
            def __init__(self, v: int, next: "Node | None" = None) -> None:
                self.v = v
                self.next = next


        def walk(n: Node | None, f: Callable[[Node], None]) -> None:
            while n is not None:
                f(n)
                n = n.next


        seen: list[Node] = []
        walk(Node(1, Node(2)), lambda n: seen.append(n))
        print([n.v for n in seen])
        seen2: list[int] = []
        walk(Node(1, Node(2)), lambda n: seen2.append(n.v))
        print(seen2)
        pick: Callable[[Node], Node | None] = lambda n: n.next
        r = pick(Node(1, Node(5)))
        print(r.v if r is not None else None, pick(Node(1)) is None)


        def pair(n: Node, *rest: Node, k: Node | None = None) -> tuple[Node, int]:
            return (n, len(rest))


        p: Callable[[Node, Node], tuple[Node, int]] = pair
        a, c = p(Node(1), Node(2))
        print(a.v, c)
        fs: list[Callable[[Node], int | Node]] = [lambda n: n.v, lambda n: n]
        for f in fs:
            x = f(Node(9))
            print(x if isinstance(x, int) else x.v)


        def fail(n: Node) -> Node:
            raise ValueError(f"no {n.v}")


        q: Callable[[Node], Node] = fail
        try:
            q(Node(3))
        except ValueError as e:
            print(e)


        def three(n: Node) -> int:
            return 3


        cb: Callable[..., int] = three
        print(cb(Node(1)))


        def boom(a: Node, b: Node = Node(8)) -> int:
            return a.v * 10 + b.v


        any_: Callable[..., int] = boom
        print(any_(Node(1)), any_(Node(1), Node(2)))
    "#});
    differential::compare(indoc! {r#"
        from collections.abc import Callable
        from typing import TypeVar


        T = TypeVar("T")


        class A:
            x = 1


        class B(A):
            y = 2


        def use(a: A) -> int:
            return a.x


        def first(f: Callable[[T], int], v: T) -> int:
            g = f
            return g(v)


        print(first(use, B()), first(lambda b: b.y, B()))


        def idt(v: T) -> T:
            return v


        h: Callable[[A], A] = idt
        print(h(B()).x)


        def cast(a: A | int) -> A | int:
            return a


        j: Callable[[A], A | int] = cast
        z = j(A())
        print(isinstance(z, A))
        d: dict[A, Callable[[A], int]] = {}
        a = A()
        d[a] = use
        print(d[a](a), len(d))
    "#});
}

#[test]
fn lambdas_in_methods_capture_self() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        class A:
            def __init__(self, x: int) -> None:
                self.x = x

            def reader(self) -> Callable[[], int]:
                return lambda: self.x

            def adder(self, n: int) -> Callable[[int], int]:
                return lambda y: self.x + n + y


        class B(A):
            def hello(self) -> Callable[[], int]:
                f = super().reader()
                return lambda: f() + 1


        a = B(1)
        r = a.reader()
        a.x = 9
        print(r(), a.adder(1)(2), a.hello()())
    "});
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def inc(x: int) -> int:
            return x + 1


        class Shape:
            def __init__(self, n: int) -> None:
                self.n = n
                self.f: Callable[[int], int] = inc

            def area(self) -> int:
                return self.n

            def same(self) -> bool:
                return self.f == inc

            def later(self) -> list[Callable[[int], int]]:
                return [lambda k: self.area() * k for i in range(3)]

            def scaled(self, k: int) -> Callable[[], tuple["Shape", int]]:
                return lambda: (self, k * self.area())

            def compare(self) -> Callable[["Shape"], bool]:
                return lambda other: self.area() < other.area()

            def me(self) -> Callable[[], "Shape"]:
                return lambda: self


        class Square(Shape):
            def area(self) -> int:
                return self.n ** 2

            def twice(self) -> Callable[[], int]:
                base = super().area()
                return lambda: base * 2 + self.area()


        s = Square(3)
        t = Shape(4)
        print(s.same(), t.same(), s.f == t.f)
        o, k = s.scaled(2)()
        print(o.area(), k, isinstance(o, Square))
        print(s.compare()(t), t.compare()(s), s.twice()())
        print(s.me()().area(), s.me()() is s)
        shapes = [s, t]
        print(max(shapes, key=lambda z: z.area()).n, [z.n for z in sorted(shapes, key=lambda z: -z.area())])
    "#});
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class Handler:
            def __init__(self, hook: "Callable[[Handler, str], str]") -> None:
                self.hook = hook
                self.log: list[str] = []

            def fire(self, event: str) -> str:
                hook = self.hook
                text = hook(self, event)
                self.log.append(text)
                return text

            def name(self) -> str:
                return "handler"


        class Loud(Handler):
            def __init__(self) -> None:
                super().__init__(lambda h, e: h.name() + e + e)

            def name(self) -> str:
                return "loud"


        def plain(h: Handler, e: str) -> str:
            return h.name() + e


        hs: list[Handler] = [Handler(plain), Loud()]
        for h in hs:
            print(h.fire("a"), h.log)
        reg: dict[str, Callable[[], Handler]] = {"l": lambda: Loud(), "h": lambda: Handler(plain)}
        print([make().name() for make in reg.values()])
        try:
            bad: Callable[[Handler, str], str] = plain
            print(bad(Loud(), "x"))
        finally:
            print("end")
    "#});
}

#[test]
fn dropping_a_function_finalizes_the_objects_it_captures() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class D:
            def __init__(self, name: str, f: Callable[[], str]) -> None:
                self.name = name
                self.f = f

            def __del__(self) -> None:
                print("start", self.name)
                self.f = lambda: ""
                print("end", self.name)


        def hold(d: D) -> Callable[[], str]:
            return lambda: d.name


        f = hold(D("a", hold(D("b", hold(D("c", lambda: "x"))))))
        print(f())
        f = lambda: "z"
        print("done")
    "#});
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class D:
            def __init__(self, name: str) -> None:
                self.name = name
                self.next: Callable[[], str] | None = None

            def __del__(self) -> None:
                print("del", self.name)
                self.next = None
                print("end", self.name)


        def hold(d: D) -> Callable[[], str]:
            return lambda: d.name


        def chain() -> Callable[[], str]:
            c = D("c")
            b = D("b")
            b.next = hold(c)
            a = D("a")
            a.next = hold(b)
            return hold(a)


        f = chain()
        print(f())
        fs = [f]
        del f
        fs = []
        print("done")
    "#});
    differential::compare(indoc! {r#"
        from collections.abc import Callable, Iterator


        class A:
            def __init__(self, f: Callable[[int], int]) -> None:
                self.f = f

            def __del__(self) -> None:
                g = self.f
                print("del", g(1))


        def outer(f: Callable[[int], int]) -> Callable[[], int]:
            a = A(f)

            def inner() -> int:
                g = a.f
                return g(5) + f(1)
            return inner


        i = outer(lambda x: x * 7)
        print(i())
        del i
        print("x")


        def double(x: int) -> int:
            return x * 2


        def gen(a: A) -> Iterator[Callable[[int], int]]:
            yield a.f
            a.f = double
            yield a.f


        for h in gen(A(lambda x: -x)):
            print(h(-3))
    "#});
}

#[test]
fn rejects_functions_that_would_bind_to_an_object() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        def inc(x: int) -> int:
            return x + 1


        class Base:
            f: Callable[[int], int] | None = None
            g: Callable[[int], int] = inc
            h: Callable[[int], int] | None = None

            def __init__(self, on: Callable[[int], int]) -> None:
                self.on = on

            def method(self) -> int:
                return self.on(1)

            @staticmethod
            def static(x: int) -> int:
                return x


        class Sub(Base):
            f = inc

            def above(self) -> int:
                g = super().g
                return g(1)


        Base.h = inc
        base = Base(inc)
        print(base.f is None, base.h is None, Base.f is None)
        held = [base.method, Base.static]
        made: Callable[[Callable[[int], int]], Base] = Base


        def use(f: Callable[[], int]) -> int:
            return f()


        print(use(base.method), use(lambda: Base.static(1)))


        def many(*fs: Callable[[int], int]) -> int:
            return len(fs)


        print(many(Base.static), Base(Base.static), sorted([1], key=Base.static))
        print(base.g(1), base.on(1))
    "}), @"
    input.py:28:13: error[unsupported-syntax] reading `g`, which a class can set to a function, through an object is not supported yet
    input.py:34:7: error[unsupported-syntax] reading `f`, which a class can set to a function, through an object is not supported yet
    input.py:34:23: error[unsupported-syntax] reading `h`, which a class can set to a function, through an object is not supported yet
    input.py:51:7: error[unsupported-syntax] reading `g`, which a class can set to a function, through an object is not supported yet
    ");
}

#[test]
fn class_attributes_hold_values_of_bounded_type_variables() {
    differential::compare(indoc! {"
        from typing import TypeVar


        class Node:
            pass


        N = TypeVar('N', bound=int)
        S = TypeVar('S', int, str)
        M = TypeVar('M', bound=Node)


        class A:
            count: int = 0
            either: int | str = 0
            node: Node | None = None


        def keep(number: N, either: S, node: M) -> None:
            A.count = number
            A.either = either
            A.node = node


        node = Node()
        keep(2, 'text', node)
        print(A().count, A().either, A().node is node)
    "});
}

#[test]
fn rejects_reading_an_object_that_can_be_a_function_through_an_object() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import TypeVar

        T = TypeVar('T')


        def show(value: object) -> str:
            return 'shown'


        def pick() -> object:
            return show


        class A:
            made: object = pick()
            put: object = 1
            kept: object = None
            number: object = 3

            def __init__(self, own: object) -> None:
                self.own = own


        class B(A):
            def above(self) -> object:
                return super().made


        def put(value: object) -> None:
            A.put = value


        def keep(value: T) -> T:
            A.kept = value
            return value


        a = A(show)
        put(show)
        keep(show)
        print(a.own == show, a.number, A.made == show)
        print(a.made, a.put, a.kept)
        match a:
            case A(put=found):
                print(found)
    "}), @"
    input.py:26:16: error[unsupported-syntax] reading `made`, which a class can set to a function, through an object is not supported yet
    input.py:42:7: error[unsupported-syntax] reading `made`, which a class can set to a function, through an object is not supported yet
    input.py:42:15: error[unsupported-syntax] reading `put`, which a class can set to a function, through an object is not supported yet
    input.py:42:22: error[unsupported-syntax] reading `kept`, which a class can set to a function, through an object is not supported yet
    input.py:44:16: error[unsupported-syntax] method `put` in a class pattern is not supported yet
    ");
}

// Storing one function leaves the calls of another by name as they were.
#[test]
fn calls_by_name_stay_direct() {
    assert_translation!(indoc! {"
        def add(a: int, b: int) -> int:
            return a + b


        def shout(text: str) -> str:
            return text + '!'


        print(add(1, 2), shout('a'))
        stored = [shout]
        print(stored[0]('b'), shout('c'))
    "});
}

#[test]
fn rejects_functions_that_cannot_be_values() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable, Iterator


        def items(n: int) -> Iterator[int]:
            yield n


        def outer(flag: bool) -> int:
            def helper() -> int:
                return 1
            def other() -> int:
                held = helper
                return held()
            fs: list[Callable[[], int]] = []
            for i in range(3):
                fs.append(lambda: i)
            n = 1
            fs.append(lambda: n)
            n = 2
            return other() + fs[0]()


        def ordered(xs: list[int], key: Callable[[int], int] | None) -> list[int]:
            return sorted(xs, key=key)


        def keyed(xs: list[int], keys: list[Callable[[int], int]]) -> list[int]:
            return sorted(xs, key=keys[0])


        made = [items]
        printers: list[Callable[[int], None]] = [print]
        if len(made) > 5:
            def choice() -> int:
                return 1
        else:
            choice = lambda: 2
        print(choice())
        untyped = lambda x: printers[0](x)
    "}), @"
    input.py:12:16: error[unsupported-operation] reading a nested function as a value in another nested function is not supported yet
    input.py:16:27: error[unsupported-operation] a lambda that a variable or a container holds and that reads `i`, which may change before the lambda runs is not supported yet
    input.py:18:23: error[unsupported-operation] a lambda that a variable or a container holds and that reads `n`, which may change before the lambda runs is not supported yet
    input.py:24:27: error[unsupported-operation] a `key` that may be `None` is not supported yet
    input.py:28:27: error[unsupported-operation] a `key` function whose return type is not known is not supported yet
    input.py:31:9: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:32:42: error[unsupported-operation] this builtin as a value that a variable or a container holds is not supported yet
    input.py:38:7: error[unsupported-operation] a name that a `def` binds on some paths and an assignment on others is not supported
    input.py:39:18: error[dynamic-type] `x` has type Unknown
    ");
}

#[test]
fn stored_calls_of_generator_functions_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable, Iterator


        def gen(n: int) -> Iterator[int]:
            yield n


        def ticks() -> Iterator[int]:
            yield 1


        def body() -> None:
            g = gen
            for y in g(4):
                print(y)


        f = gen
        for x in f(3):
            print(x)
        body()
        fs: dict[str, Callable[[], Iterator[int]]] = {}
        fs[\"a\"] = ticks
        for z in fs[\"a\"]():
            print(z)


        class Holder:
            def __init__(self) -> None:
                self.f: Callable[[], Iterator[int]] = ticks

            def run(self) -> None:
                for w in self.f():
                    print(w)


        def go(f: Callable[[], Iterator[int]]) -> int:
            total = 0
            for v in f():
                total += v
            return total


        h = go
        print(h(ticks))
    "}), @"
    input.py:13:9: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:14:14: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:18:5: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:19:10: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:23:11: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:24:10: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:30:47: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:33:18: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:39:14: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:45:9: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    ");
}

#[test]
fn direct_calls_of_generator_functions_stay_accepted() {
    differential::compare(indoc! {r"
        from collections.abc import Callable, Iterable, Iterator


        def ticks() -> Iterator[int]:
            yield 1


        def go(f: Callable[[], Iterator[int]]) -> int:
            total = 0
            for x in f():
                total += x
            return total


        def listy() -> list[int]:
            return [4, 5]


        holder: Callable[[], Iterable[int]] = listy
        total = 0
        for x in holder():
            total += x
        print(total, go(ticks))
    "});
}

#[test]
fn stored_functions_take_keywords_and_unpacked_arguments() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def add(a: int, b: int = 10, *, c: int = 100) -> int:
            return a + b + c


        def pos(a: int, /, b: int, *, c: int = 3) -> int:
            return a * 10 + b + c


        def tag(*args: int, **kw: int) -> str:
            return str(args) + str(sorted(kw.items()))


        def fact(n: int, acc: int = 1) -> int:
            if n <= 1:
                return acc
            return fact(n - 1, acc=acc * n)


        def main() -> None:
            f = add
            print(f(1), f(1, c=3), f(b=2, a=1), f(a=1, c=2, b=0))
            print(f(*[1, 2], c=5), f(**{"a": 4, "c": 1}), f(*[1], **{"b": 2}))
            print(f(1, **{"c": 7}), f(*(1,), c=0))
            p = pos
            print(p(1, b=2), p(1, 2, c=9), p(*[4], b=5))
            t = tag
            print(t(1, 2, x=3, **{"y": 4}), t(*[1], **{"z": 5}), t(x=1))
            g: Callable[..., int] = add
            print(g(1, b=2), g(*[1], c=2))
            r = fact
            print(r(5), r(n=4), r(*[3], acc=2))


        main()
    "#});
}

#[test]
fn keywords_and_unpacking_on_stored_functions_raise_type_errors() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def add(a: int, b: int = 10, *, c: int = 100) -> int:
            return a + b + c


        def attempt(f: Callable[..., int], keywords: dict[str, int], positional: list[int]) -> None:
            try:
                print(f(*positional, **keywords))
            except TypeError:
                print("TypeError")


        def main() -> None:
            attempt(add, {"a": 1, "z": 2}, [])
            attempt(add, {"a": 1, "b": 2}, [4])
            attempt(add, {}, [])
            attempt(add, {"b": 1}, [1, 2, 3])
            attempt(add, {"c": 1}, [1])
            attempt(add, {"c": 1}, [1, 2])
            attempt(abs, {"x": -1}, [])
            attempt(abs, {}, [-2])
            attempt(abs, {}, [-2, 3])
            m1: dict[str, int] = {"a": 1}
            m2: dict[str, int] = {"a": 2}
            f: Callable[..., int] = add
            try:
                print(f(**m1, **m2))
            except TypeError:
                print("duplicate")
            print(f(1, **{"c": 2}))


        main()
    "#});
}

#[test]
fn stored_calls_evaluate_the_callee_then_the_arguments_in_order() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def trio(a: int, b: int, c: int = 0) -> str:
            return str(a) + str(b) + str(c)


        def trace(tag: str, value: int) -> int:
            print("argument", tag)
            return value


        def pick(tag: str) -> int:
            print("callee", tag)
            return 0


        def main() -> None:
            table: list[Callable[..., str]] = [trio, trio]
            print(table[pick("first")](b=trace("b", 2), a=trace("a", 1), c=trace("c", 3)))
            print(table[pick("second")](*[trace("star", 1)], c=trace("c", 4), **{"b": trace("map", 5)}))
            fs: dict[str, Callable[..., str]] = {"t": trio}
            print(fs["t"](*[trace("x", 1), trace("y", 2)], **{"c": trace("z", 9)}))


        main()
    "#});
}

#[test]
fn stored_functions_reject_duplicate_names_before_they_run() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def pair(a: int, b: int) -> int:
            print("ran")
            return a + b


        def main() -> None:
            f: Callable[..., int] = pair
            left: dict[str, int] = {"a": 1}
            right: dict[str, int] = {"a": 2, "b": 3}
            try:
                print(f(b=0, **left, **right))
            except TypeError:
                print("TypeError")
            print(f(*[1], **{"b": 2}))


        main()
    "#});
}

#[test]
fn stored_builtins_take_no_keywords_except_str() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def convert(f: Callable[..., str]) -> None:
            print(repr(f(object=1)))
            print(repr(f()))


        def magnitude(f: Callable[..., int]) -> None:
            try:
                print(f(x=-3))
            except TypeError:
                print("TypeError")
            print(f(-3))


        convert(str)
        magnitude(abs)
    "#});
}

#[test]
fn keyword_arguments_evaluate_after_the_positional_and_starred_ones() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def say(t: str, x: int) -> int:
            print(t)
            return x


        def saylist(t: str) -> list[int]:
            print(t)
            return [1, 2]


        def mapping(t: str) -> dict[str, int]:
            print(t)
            return {"d": 5}


        def base(a: int, b: int, c: int = 0, d: int = 9) -> str:
            return f"{a}{b}{c}{d}"


        f: Callable[..., str] = base
        print(f(c=say("kw", 1), *saylist("star")))
        print(base(c=say("kw", 1), *saylist("star"), d=say("kw2", 2)))
        print(f(*saylist("star2"), c=say("k", 1), **mapping("map")))
        print(base(*saylist("s1"), c=say("k", 1), **mapping("m2")))
    "#});
}

#[test]
fn callable_parameters_take_keywords_and_unpacked_arguments() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def base(a: int, b: int = 1) -> str:
            return f"base{a}{b}"


        def use(g: Callable[[int, int], str], xs: tuple[int, int]) -> str:
            return g(*xs)


        def use_kw(g: Callable[..., str], n: int) -> str:
            return g(n, b=2)


        def unpack_list(h: Callable[[int, int], str], xs: list[int]) -> str:
            return h(*xs)


        print(use(base, (1, 2)), use(lambda a, b: "lam", (3, 4)), unpack_list(base, [1, 2]))
        print(use_kw(base, 7))
    "#});
}

#[test]
fn unions_and_narrowed_globals_take_keywords_and_unpacked_arguments() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def a(x: int, y: int = 2) -> int:
            return x + y


        def b(x: int, y: int = 3) -> int:
            return x * y


        def pick(n: int) -> int:
            f = a if n else b
            return f(x=3, y=4)


        def base(a: int, b: int, c: int = 0, d: int = 9) -> str:
            return f"{a}{b}{c}{d}"


        f: Callable[..., str] = base
        print(f(1, b=2), f(*[1, 2]), pick(1), pick(0))
    "#});
}

#[test]
fn calls_whose_arguments_rebind_or_reassign_the_callee_run() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def base(a: int, b: int = 1) -> str:
            return f"base{a}{b}"


        def other(a: int, b: int = 1) -> str:
            return f"other{a}{b}"


        f: Callable[..., str] = base


        def swap() -> int:
            global f
            f = other
            return 1


        def main() -> None:
            g: Callable[..., str] = base
            other_g: Callable[..., str] = other
            print(g(*(g := other_g, 1)[1:]))
            print(g(2, b=3))
            print(f(swap(), b=2))
            print(f(*[swap(), 5]))


        main()
    "#});
}

#[test]
fn one_name_from_two_mappings_raises_type_error() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def pair(a: int, b: int = 1) -> str:
            return f"pair{a}{b}"


        def main() -> None:
            f: Callable[..., str] = pair
            m1: dict[str, int] = {"b": 2}
            m2: dict[str, int] = {"b": 3}
            try:
                print(f(1, **m1, **m2))
            except TypeError:
                print("TypeError")
            try:
                print(pair(1, **m1, **m2))
            except TypeError:
                print("TypeError")


        main()
    "#});
}

#[test]
fn functions_that_are_objects_compare_with_their_methods() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class F:
            def __call__(self) -> int:
                return 1

            def __eq__(self, other: object) -> bool:
                print("eq")
                return True

            def __bool__(self) -> bool:
                print("bool")
                return False


        def one() -> int:
            return 1


        fs: list[Callable[[], int]] = [F(), one]
        print(fs[0] == fs[1], fs[1] == fs[1])
        f = fs[0]
        print(f == one, one == f)
        if f:
            print("yes")
    "#});
}
