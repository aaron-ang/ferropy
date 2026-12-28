import copy
import functools
import inspect
import os
import pickle
import sys
import traceback
from enum import Enum
from typing import Protocol

native = bool(os.environ.get("FERROPY_EXTENSION"))
if native:
    if os.environ["PYTHONOPTIMIZE"] != "0":
        import types

        sys.modules["ferropy"] = types.ModuleType("ferropy")

import shapes
from shapes import (
    Animal, Base, Child, Color, Dog, Divider, Doubled, Frozen, Hybrid, Pair, Point,
    Robot, Shadow, Sized, Slotted, Span, Tagged, Tripled, Version, hidden, make_point, snapshot,
)

p = Point(3, 4)
print(p.norm(), p.shifted(), p.shifted(2, dy=5), p(2), repr(p), len(p), list(p))
print(isinstance(p, Point), Point.__module__, Point.__qualname__, Point.__doc__, Point.scale)
print(inspect.signature(Point), inspect.signature(p.shifted), Point.norm.__qualname__)
print(p == Point(3, 4), hash(p) == hash(Point(3, 4)), {p: 1}[Point(3, 4)])
with p as entered:
    print(entered.x, p.x)
print(p.length(), p.x, sorted([Version(3), Version(1)])[0].major, Version(2) > Version(1), Version(2) <= Version(1))
print(Pair(1, 2).total(), Frozen(3).doubled(), Slotted(4).tripled(), Pair(1, 2) == Pair(1, 2))
print(Color.RED.label(), Color.GREEN.label(), Span(2, 7).length(), Span(1, 2))
print(isinstance(Divider(), Sized), Sized.__name__)
print(Animal("cat").describe(), Dog("rex").describe(), Hybrid("h").speak(), Hybrid("h").describe())
print([cls.__name__ for cls in Hybrid.__mro__])
print(Child().who(), Base[int], Tagged[str], Doubled(4), Tripled(4))
print(Shadow.size_of, Shadow().value(), Shadow.second is Point)
class Loud(Dog):
    def speak(self) -> str:
        return "WOOF"


class Late(Base):
    pass


class LateTagged(Tagged, tag="late"):
    pass


print(Loud("max").describe(), Point(1, 2).length())
print(snapshot(), Doubled.__qualname__)
print(pickle.loads(pickle.dumps(p)) == p, copy.copy(p) == p, copy.deepcopy(p) == p)
print(pickle.loads(pickle.dumps(p.norm)).__self__ == p)
try:
    Divider().divide(0)
except ZeroDivisionError as error:
    print(type(error).__name__, str(error))
    print([frame.name for frame in traceback.extract_tb(error.__traceback__)])
print(make_point().norm(), hidden().value())
Point.norm = lambda self: 99
print(p.norm())
if native:
    assert not hasattr(shapes, "Secret")
    calls = []

    def profile(frame, event, argument):
        if event == "call" and frame.f_code.co_name in {"norm", "__init__"}:
            calls.append(frame.f_code.co_name)

    sys.setprofile(profile)
    Point(1, 1)
    sys.setprofile(None)
    assert calls == [], calls
    try:
        pickle.dumps(hidden())
    except pickle.PicklingError:
        pass
    else:
        raise AssertionError("pickled a hidden class")
