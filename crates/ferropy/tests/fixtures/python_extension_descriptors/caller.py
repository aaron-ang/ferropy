import inspect
import os
import sys

from shapes import Dial, Gauge, Meter, Ruler, Shape, Square, Temperature

native = bool(os.environ.get("FERROPY_EXTENSION"))
calls: list[str] = []


def profile(frame, event, argument):
    if event == "call" and frame.f_globals.get("__name__") == "shapes" and frame.f_code.co_name in {"celsius", "doubled", "scale", "boiling", "area", "describe", "level", "size", "__init__"}:
        calls.append(frame.f_code.co_name)


if native:
    sys.setprofile(profile)


t = Temperature(20.0)
print(t.celsius, Temperature.scale(2.0), Temperature.boiling().celsius, t.doubled, t.doubled)
t.celsius = 30.0
print(t.celsius, t.history, t.doubled, Temperature(5.0).doubled)
del t.celsius
print(t.celsius, t._celsius)
print(Square(3).area(), Square(3).describe(), Square(2).area())
print(Temperature.celsius.fset is not None, Temperature.celsius.fdel is not None)
print(Square.describe.__final__, Shape.area.__isabstractmethod__, getattr(Square.area, "__isabstractmethod__", None))
print(inspect.signature(Temperature.scale), inspect.signature(Temperature.boiling))


class Partial(Shape):
    pass


try:
    Partial()
except TypeError as error:
    print(type(error).__name__)
print(sorted(Shape.__abstractmethods__))
print(Gauge().level, Dial().level, Meter().size)
try:
    Ruler()
except TypeError:
    print("abstract")


if native:
    sys.setprofile(None)
    assert calls == [], calls
