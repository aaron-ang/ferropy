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

// Storing one function leaves the calls of another by name as they were.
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


        def gen(a: A) -> Iterator[Callable[[int], int]]:
            yield a.f
            a.f = abs
            yield a.f


        for h in gen(A(lambda x: -x)):
            print(h(-3))
    "#});
}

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
    input.py:28:27: error[unsupported-operation] a function that a variable or a container holds as a `key` is not supported yet
    input.py:31:9: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:32:42: error[unsupported-operation] this builtin as a value that a variable or a container holds is not supported yet
    input.py:38:7: error[unsupported-operation] a name that a `def` binds on some paths and an assignment on others is not supported
    input.py:39:18: error[dynamic-type] `x` has type Unknown
    ");
}
