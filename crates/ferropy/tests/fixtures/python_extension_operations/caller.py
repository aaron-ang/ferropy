import os
import random
import sys

import operations


class Numbers(list):
    def append(self, value):
        super().append(value + 5)

    def __getitem__(self, index):
        return super().__getitem__(index) + 17

    def __len__(self):
        return super().__len__() + 3


class Mapping(dict):
    def get(self, key, default=None):
        return super().get(key, default) + 11

    def __getitem__(self, key):
        return super().__getitem__(key) + 7


calls = []


def profile(frame, event, argument):
    if event == "call" and frame.f_globals.get("__name__") == "operations":
        calls.append(frame.f_code.co_name)


if os.environ.get("FERROPY_EXTENSION"):
    sys.setprofile(profile)

cases = 0


def evaluate(name, *arguments):
    global cases
    before = ascii(arguments)
    try:
        result = ("ok", getattr(operations, name)(*arguments))
    except Exception as error:
        result = ("error", type(error).__name__, str(error))
    print(name, before, ascii(result))
    cases += 1


rng = random.Random(0)
for _ in range(64):
    start = rng.randint(-80, 80)
    stop = rng.randint(-80, 80)
    step = rng.randint(-8, 8)
    values = [rng.randint(-1000, 1000) for _ in range(rng.randrange(12))]
    left = rng.randint(-(10**30), 10**30)
    right = rng.randint(-100, 100)
    evaluate("range_total", start, stop, step)
    evaluate("list_total", values.copy())
    evaluate("list_operations", values.copy(), left, rng.randint(-16, 16))
    evaluate("dict_operations", {"a": start, "b": stop}, rng.choice(["a", "c"]), step, left)
    evaluate("integer_operations", left, right)
    evaluate("float_operations", rng.uniform(-1e6, 1e6), rng.uniform(-1e3, 1e3))
    evaluate("math_operations", rng.uniform(-1e6, 1e6))
    evaluate("square_root", rng.uniform(-1e6, 1e6))
    evaluate("sums", [rng.uniform(-1e6, 1e6) for _ in range(rng.randrange(12))])
    evaluate("bit_operations", left, right, rng.randint(-2, 80))
    evaluate("encode", values)
    evaluate("accumulated", values)
    evaluate("text_operations", "".join(rng.choices(" aA\t\nßİé\u0301😀", k=rng.randrange(24))))

for start in [-(10**100), -1, 0, 1, 10**100]:
    for step in [-3, -1, 0, 1, 3]:
        evaluate("range_total", start, start + 11, step)

for value in [0.0, -0.0, float("inf"), float("-inf"), float("nan"), 5e-324, 1e308]:
    evaluate("math_operations", value)
    evaluate("square_root", value)
    for divisor in [0.0, -0.0, 1.0, -1.0, float("inf")]:
        evaluate("float_operations", value, divisor)

evaluate("list_total", Numbers([1, 2, 3]))
evaluate("list_operations", Numbers([1, 2, 3]), 4, -1)
evaluate("dict_operations", Mapping(a=2), "a", 3, 4)
evaluate("dict_operations", Mapping(a=2), "missing", 3, 4)
evaluate("sums", [1e100, 1.0, -1e100])
evaluate("sums", [float("inf"), float("-inf")])
evaluate("text_operations", "\ud800\u0000\udfff")

if os.environ.get("FERROPY_EXTENSION"):
    sys.setprofile(None)
    assert not calls, calls

print("cases:", cases)
