import os
import pickle
import sys

from shapes import Cell, Child, Point, _Sized, ___, __Anonymous

native = bool(os.environ.get("FERROPY_EXTENSION"))
calls: list[str] = []


def profile(frame, event, argument):
    if event == "call" and frame.f_globals.get("__name__") == "shapes" and frame.f_code.co_name in {"__init__", "__repr__", "__add_to", "plus", "offset", "bump", "key", "width", "wider", "value", "push", "total", "__total"}:
        calls.append(frame.f_code.co_name)


if native:
    sys.setprofile(profile)


p = Point(1, 2)
q = Point(3, 4)
print(p, p.plus(q), p.offset(10), p.key())
p.bump()
print(p, p.key(), sorted(vars(p)))
print(p._Point__x, p._Point__y, p.__dict__["_Point__x"])
print(Point.__init__.__qualname__, Point.plus.__qualname__, Point.__module__)
print(vars(Child(5, 6)).keys() == {"_Point__x", "_Point__y", "_Child__x", "__hidden__"})
child = Child(5, 6)
print(child, child.child_x(), child.plus(q))
print(_Sized(3).width(), _Sized(3).wider(_Sized(2)), sorted(vars(_Sized(4))))
print(__Anonymous().value(), sorted(vars(__Anonymous())))
print(___().value(), sorted(vars(___())))
cell = Cell()
cell.push(2)
cell.push(5)
print(cell.total(), sorted(vars(cell)))
print(pickle.loads(pickle.dumps(p)).key(), sorted(vars(pickle.loads(pickle.dumps(q)))))
try:
    p.__x
except AttributeError as error:
    print(type(error).__name__, error.name)


if native:
    sys.setprofile(None)
    assert calls == [], calls
