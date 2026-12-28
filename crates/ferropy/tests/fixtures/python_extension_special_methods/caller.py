import operator
import os
import pickle
import sys

import shapes
from shapes import Bag, Countdown, Guard, IntStack, Scale, Shelf, Stack, Vec

interpreted = []


def trace(frame, event, argument):
    if event == "call" and os.path.basename(frame.f_code.co_filename) == "shapes.py":
        interpreted.append(frame.f_code.co_qualname)


def raised(action):
    try:
        return action()
    except Exception as error:
        return type(error).__name__


def operators():
    a, b = Vec(1, 2), Vec(3, 4)
    print(a + b, 5 + a, -a, abs(b), a == Vec(1, 2), a != b, a == 3, a < b, b > a)
    print(hash(a) == hash(Vec(1, 2)), {a: 1}[Vec(1, 2)])
    print(shapes.combine(a, b), shapes.smallest([b, a]))
    same = a
    same += b
    print(same is a, a)
    print(raised(lambda: a < 3), raised(lambda: a - b), raised(lambda: a + "x"))


def protocols():
    bag = Bag([1, 2, 3])
    print(len(bag), 2 in bag, bag[1], bool(bag), bool(Bag([0])), int(bag), float(bag))
    print(operator.index(bag), "abcd"[bag], list(bag), raised(lambda: bag[10]))
    print(shapes.use(bag), bag.items)
    del bag[0]
    print(bag.items)


def generics():
    stack = Stack[int]()
    stack.push(1)
    stack.push(2)
    print(len(stack), stack[0], stack.pop(), shapes.drain(stack))
    print(Stack[str].__origin__ is Stack, Stack.__parameters__, IntStack.__orig_bases__)
    numbers = IntStack()
    numbers.push(4)
    numbers.push(5)
    print(numbers.total(), shapes.drain(numbers), IntStack.__mro__)
    numbers.push(8)
    print(pickle.loads(pickle.dumps(numbers)).items)


def iteration():
    print(list(Countdown(3)), sum(Countdown(5)), shapes.total(Countdown(4)))
    print(sorted(Shelf(["b", "a"])), shapes.join(Shelf(["x", "y"])), "q" in Shelf(["q"]))
    count = Countdown(2)
    print(iter(count) is count, next(count), shapes.step(count), next(count, "end"))
    print(raised(lambda: shapes.step(count)))
    first, *rest = Shelf(["p", "q", "r"])
    print(first, rest, dict(zip(Shelf(["k"]), Countdown(1))))


def calls():
    scale = Scale(3)
    print(scale(2), scale(2, shift=5), shapes.scaled(scale, 4), callable(scale))
    guard = Guard()
    with guard as log:
        log.append("body")
    with guard:
        raise ValueError("suppressed")
    print(guard.log)


sys.setprofile(trace)
for check in (operators, protocols, generics, iteration, calls):
    check()
sys.setprofile(None)
if "FERROPY_EXTENSION" in os.environ:
    assert interpreted == [], interpreted
