from __future__ import annotations

import inspect
import os
import pickle
import sys
import traceback

native = bool(os.environ.get("FERROPY_EXTENSION"))
if native:
    marker = object()
    if os.environ["PYTHONOPTIMIZE"] != "0":
        import types

        marker = types.ModuleType("ferropy")
        sys.modules["ferropy"] = marker

import fastmath

if native:
    assert sys.modules.get("ferropy", marker) is marker
    if os.environ["PYTHONOPTIMIZE"] == "0":
        assert "ferropy" not in sys.modules

class Number(int):
    def __mul__(self, other):
        return "subclass multiplication"


class Text(str):
    pass


print(fastmath.square(2**80), fastmath.square(Number(4)))
text = Text("owned text")
print(fastmath.preserve(text) is text)
print(fastmath.divide(8), fastmath.divide(8, offset=3))
print(inspect.signature(fastmath.divide))
fastmath.divide.__defaults__ = (4,)
fastmath.divide.__kwdefaults__ = {"offset": 5}
print(fastmath.divide(8))
for function in [
    fastmath.constant_integer,
    fastmath.constant_float,
    fastmath.constant_string,
    fastmath.constant_bytes,
    fastmath.folded,
]:
    print(function() is function())
left = fastmath.containers()
right = fastmath.containers()
print(left == right, all(a is not b for a, b in zip(left, right)))
print(fastmath.factorial(8))
print(fastmath.caught())
globals_ = fastmath.factorial.__globals__
helper = globals_["_factorial"]
globals_["_factorial"] = lambda n: 7
print(fastmath.factorial(4))
globals_["_factorial"] = helper
print(pickle.loads(pickle.dumps(fastmath.square)) is fastmath.square)


class Holder:
    method = fastmath.preserve


holder = Holder()
print(holder.method() is holder)
try:
    fastmath.fail(0)
except ZeroDivisionError as error:
    print(type(error).__name__, str(error))
    print([frame.name for frame in traceback.extract_tb(error.__traceback__)])
    print(error.__traceback__.tb_next.tb_frame.f_locals["n"])
for call in [lambda: fastmath.divide(), lambda: fastmath.divide(a=4), lambda: fastmath.square(nope=4)]:
    try:
        call()
    except TypeError as error:
        print(type(error).__name__, str(error))

if native:
    assert not hasattr(fastmath, "hidden")
    assert not hasattr(fastmath, "_factorial")
    calls = []

    def profile(frame, event, argument):
        if event == "call" and frame.f_code.co_name in {"square", "_factorial", "factorial"}:
            calls.append(frame.f_code.co_name)

    sys.setprofile(profile)
    fastmath.square(12)
    fastmath.factorial(4)
    sys.setprofile(None)
    assert calls == [], calls

    def replacement(x):
        return x + 1

    fastmath.square.__code__ = replacement.__code__
    assert fastmath.square(5) == 6
