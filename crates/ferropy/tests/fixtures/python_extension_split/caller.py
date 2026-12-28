import os
import sys

import shapes
from shapes import Split

native = bool(os.environ.get("FERROPY_EXTENSION"))
calls = []


def profile(frame, event, argument):
    if event == "call" and frame.f_code.co_name in {"boom", "p", "m", "q"}:
        calls.append(frame.f_code.co_name)


if native:
    assert type(shapes.boom).__name__ == "NativeFunction"
    assert type(Split.__dict__["p"].fget).__name__ == "NativeFunction"
    assert type(Split.__dict__["m"]).__name__ == "NativeFunction"
    assert type(Split.__dict__["q"].__func__).__name__ == "NativeFunction"
    sys.setprofile(profile)
print(shapes.boom(1), Split().p, Split().m(), Split.q())
sys.setprofile(None)
assert calls == [], calls
