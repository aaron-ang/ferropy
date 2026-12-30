from collections.abc import Iterator


# A function that raises `StopIteration` ends the iterator that calls it.
def stops(n: int) -> int:
    if n == 2:
        raise StopIteration(12)
    return n


for x in map(stops, [1, 2, 3]):
    print(x)
print(list(map(stops, [1, 2, 3])), sum(map(stops, [1, 2, 3])))
print(next(map(stops, [2]), 7))
for i, x in enumerate(map(stops, [1, 2, 3])):
    print(i, x)
try:
    for a, b in zip(map(stops, [1, 2, 3]), [1, 2, 3], strict=True):
        print(a, b)
except ValueError:
    print("strict")
except StopIteration:
    print("SI")
try:
    next(map(stops, [2]))
except StopIteration as stop:
    print(stop.args)


def picks(n: int) -> bool:
    return stops(n) > 0


print(list(filter(picks, [1, 2, 3])), tuple(map(stops, [1, 2, 3])), any(map(stops, [2, 1])))
print(max(map(stops, [1, 2, 3])), sorted(map(stops, [1, 2, 3])), set(map(stops, [1, 2])))
print([x for x in map(stops, [1, 2, 3])], dict(zip(map(stops, [1, 2]), "ab")))
print(list(zip([1, 2, 3], map(stops, [1, 2, 3]))))
g = (x for x in map(stops, [1, 2, 3]))
for x in g:
    print("g", x)


def delegates() -> Iterator[tuple[int, int]]:
    yield from zip(map(stops, [1, 2, 3]), [1, 2, 3], strict=True)


try:
    for pair in delegates():
        print(pair)
except ValueError:
    print("strict")
