import os
import sys

native = bool(os.environ.get("FERROPY_EXTENSION"))
calls: list[str] = []


def profile(frame, event, argument):
    if event == "call" and frame.f_globals.get("__name__") in {"app", "helpers", "shared"} and frame.f_code.co_name in {"run", "helper"}:
        calls.append(frame.f_code.co_name)


if native:
    sys.setprofile(profile)

import app

print(app.run())
if native:
    sys.setprofile(None)
    assert calls == []
print(sorted(name for name in sys.modules if name in {"app", "helpers", "shared"}))
print(sys.modules["helpers"].shared is sys.modules["shared"])
for name in ("app", "helpers", "shared"):
    module = sys.modules[name]
    spec = module.__spec__
    print(name, module.__name__, module.__package__, spec.name, repr(spec.parent))
    if name != "app":
        print(name, os.path.relpath(module.__file__, os.path.dirname(app.__file__)))
