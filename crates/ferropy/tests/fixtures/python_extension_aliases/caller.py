import os
import sys

import aliases

calls = []


def profile(frame, event, argument):
    if event == "call":
        calls.append(frame.f_code.co_name)


def record(call):
    calls.clear()
    sys.setprofile(profile)
    try:
        return call()
    finally:
        sys.setprofile(None)


names = aliases.run.__globals__
print(record(lambda: aliases.run(4)))
assert "helper" not in calls or not os.environ.get("FERROPY_EXTENSION"), calls
print(aliases.same(), aliases.defaults(0), aliases.containers(), aliases.paired())
print(aliases.recursive(3) is aliases.recursive)
print(aliases.first())
print(names["alias"] is names["helper"], names["exported"] is aliases.run)
print(names["table"]["helper"] is names["helper"])
print(aliases.defaults.__kwdefaults__["function"] is names["helper"])
print([function.__name__ for function in names["pair"]])
print([aliases.run.__code__.co_firstlineno, names["continued"].__code__.co_firstlineno])
print(sorted(name for name in names if name.startswith("__ferropy")))
