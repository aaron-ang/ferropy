use indoc::indoc;

use crate::differential;

#[test]
fn weakref_tracks_object_lifetime_and_callbacks() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable
        import weakref


        class Node:
            def __init__(self, label: str) -> None:
                self.label = label


        events: list[str] = []


        def on_drop(tag: str) -> Callable[[weakref.ref[Node]], None]:
            def cb(r: weakref.ref[Node]) -> None:
                events.append(f"{tag}:{r() is None}:{r.__callback__ is None}")
            return cb


        n = Node("alpha")
        r1 = weakref.ref(n)
        r2 = weakref.ref(n)
        r3 = weakref.ref(n, on_drop("first"))
        r4 = weakref.ref(n, on_drop("second"))

        print(r1 is r2, r1 == r2, r1 == r3, r3 is r4, bool(r1))
        print(isinstance(r1, weakref.ref), type(r1) is weakref.ref, weakref.ref is weakref.ReferenceType)
        print(r1.__callback__ is None, r3.__callback__ is not None)
        alive = r1()
        if alive is not None:
            print(alive.label)
        del alive
        del n

        print(r1() is None, bool(r1), r1 == r1, r1 == r3, r3 == r4)
        print(r3.__callback__ is None)
        print(events)
    "#});
}

#[test]
fn dropped_weakref_does_not_run_callback() {
    differential::compare(indoc! {r#"
        import weakref


        class Box:
            def __init__(self, x: int) -> None:
                self.x = x


        called: list[int] = []


        def cb(r: weakref.ref[Box]) -> None:
            called.append(1)


        b = Box(7)
        r: weakref.ref[Box] | None = weakref.ref(b, cb)
        r = None
        del b
        print(called)
    "#});
}

#[test]
fn weakref_respects_slots_and_del_resurrection() {
    differential::compare(indoc! {r#"
        import weakref


        class SlottedWeak:
            __slots__ = ("value", "__weakref__")

            def __init__(self, value: int) -> None:
                self.value = value


        sw = SlottedWeak(42)
        rw = weakref.ref(sw)
        got = rw()
        if got is not None:
            print("slotted", got.value)
        del got
        del sw
        print("slotted dead", rw() is None)

        kept: list["Phoenix"] = []
        log: list[str] = []


        class Phoenix:
            def __init__(self, name: str) -> None:
                self.name = name

            def __del__(self) -> None:
                log.append(f"del:{self.name}")
                if not kept:
                    kept.append(self)


        p = Phoenix("rise")
        rp = weakref.ref(p, lambda r: log.append(f"cb:{r() is None}"))
        del p
        print("resurrected", rp() is not None, log)
        kept.clear()
        print("gone", rp() is None, log)
    "#});
}

#[test]
fn weakref_hash_and_equality() {
    differential::compare(indoc! {r#"
        import weakref


        class Key:
            def __init__(self, value: int) -> None:
                self.value = value

            def __eq__(self, other: object) -> bool:
                if isinstance(other, Key):
                    return self.value == other.value
                return NotImplemented

            def __hash__(self) -> int:
                return self.value * 31


        a = Key(3)
        b = Key(3)
        c = Key(4)
        ra = weakref.ref(a)
        rb = weakref.ref(b)
        rc = weakref.ref(c)
        print(ra == rb, ra == rc, hash(ra) == hash(rb))
        cached = hash(ra)
        del a
        print(hash(ra) == cached, ra == rb, ra == ra)
    "#});
}

#[test]
fn weakref_rejects_slotted_class_without_weakref_slot() {
    differential::compare_error(indoc! {r#"
        import weakref


        class Tight:
            __slots__ = ("x",)

            def __init__(self, x: int) -> None:
                self.x = x


        t = Tight(1)
        weakref.ref(t)
    "#});
}

#[test]
fn weakref_rejects_non_weakrefable_builtin() {
    differential::compare_error(indoc! {r#"
        import weakref


        weakref.ref(123)
    "#});
}

#[test]
fn hashing_dead_unhashed_weakref_raises_type_error() {
    differential::compare_error(indoc! {r#"
        import weakref


        class Item:
            pass


        x = Item()
        r = weakref.ref(x)
        del x
        hash(r)
    "#});
}
