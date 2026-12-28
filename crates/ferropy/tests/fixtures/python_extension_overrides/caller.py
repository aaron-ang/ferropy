import os
import sys

from shapes import Base, Child

native = bool(os.environ.get("FERROPY_EXTENSION"))
calls: list[str] = []


def profile(frame, event, argument):
    if event == "call" and frame.f_globals.get("__name__") == "shapes" and frame.f_code.co_name in {"name"}:
        calls.append(frame.f_code.co_name)


if native:
    sys.setprofile(profile)


print(Base().name(), Child().name())
print(Child.name.__override__)

if native:
    sys.setprofile(None)
    assert calls == [], calls
