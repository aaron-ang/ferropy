use indoc::indoc;

use crate::differential;

#[test]
fn replacing_method_on_class_updates_calls_and_inheritance() {
    differential::compare(indoc! {r#"
        class Greeter:
            def __init__(self, prefix: str) -> None:
                self.prefix = prefix

            def greet(self, name: str) -> str:
                return f"{self.prefix} {name}"

            def unchanged(self) -> str:
                return self.prefix


        class LoudGreeter(Greeter):
            def shout(self, name: str) -> str:
                return super().greet(name).upper()


        def excited(self: Greeter, name: str) -> str:
            return f"{self.prefix} {name}!!!"


        g = Greeter("hi")
        sub = LoudGreeter("yo")
        print("before", g.greet("world"), Greeter.greet(g, "all"), sub.greet("sub"), sub.shout("sub"))
        bound_before = g.greet
        Greeter.greet = excited
        print("after", g.greet("world"), Greeter.greet(g, "all"), sub.greet("sub"), sub.shout("sub"))
        print("bound_before", bound_before("old"))
        bound_after = g.greet
        print("bound_after", bound_after("new"))
        print("unchanged", g.unchanged(), sub.unchanged())
    "#});
}

#[test]
fn replacing_method_multiple_times_and_restoring() {
    differential::compare(indoc! {r#"
        class Counter:
            def __init__(self, base: int) -> None:
                self.base = base

            def step(self, n: int) -> int:
                return self.base + n


        def double_step(self: Counter, n: int) -> int:
            return self.base + n * 2


        c = Counter(10)
        original = Counter.step
        print(c.step(3))
        Counter.step = double_step
        print(c.step(3))
        Counter.step = original
        print(c.step(3))
    "#});
}

#[test]
fn unmodified_methods_keep_direct_calls() {
    let translated = differential::translation(indoc! {r#"
        class Box:
            def __init__(self, x: int) -> None:
                self.x = x

            def patched(self) -> int:
                return self.x

            def direct(self) -> int:
                return self.x + 1


        def other(self: Box) -> int:
            return self.x * 2


        b = Box(3)
        Box.patched = other
        print(b.patched(), b.direct())
    "#});
    // `direct` is never replaced, so it must stay a direct Rust function call
    // rather than going through a `Global<rt::Function>` slot.
    assert!(
        translated.contains("f2(&"),
        "expected direct call to unmodified method:\n{translated}"
    );
}
