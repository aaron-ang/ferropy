

def say(n: int) -> int:
    print("say", n)
    return n


def sizes(d: dict[str, int], n: int) -> None:
    print(len(range(n)), len(range(say(1), say(n))), len(range(n, 0, -3)), len(range(0, n, 4)))
    print(len(d.keys()), len(d.values()), len(d.items()))
    print(bool(d.keys()), not d.values(), "some" if d.items() else "none")
    if d.keys():
        print("keys")
    elif range(n):
        print("range")
    else:
        print("empty")
    if d.values() and range(n) or not (d.keys() or n):
        print("both or neither")
    while range(n):
        n -= 1
    print([x for x in [1, 2] if range(x - 1)])
    assert not range(5, 5)
    match n:
        case 0 if range(1, say(3)):
            print("guard")
        case _:
            pass


sizes({}, 0)
sizes({}, 7)
sizes({"a": 1}, -2)
sizes({"a": 1}, 10)
print(len(range(-(2**63), 2**62)) if False else len(range(-(2**62), 2**62 - 1)))
print(bool(range(-(2**70), 2**70)), len(range(2**70, 2**70 + 5, 2)), len(range(5, -(2**62), -1)))
try:
    print(len(range(2**70)))
except OverflowError:
    print("OverflowError")
print(list(reversed(range(2**70, 2**70 + 5, 2))), list(reversed(range(3, 3))), list(reversed(range(9, 0, -4))))
