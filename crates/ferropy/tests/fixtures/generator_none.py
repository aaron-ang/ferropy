from collections.abc import Iterator


def matched(n: int) -> Iterator[int]:
    match (yield 1):
        case None:
            yield 2
    match n:
        case 1 if (yield 3) is None:
            yield 4


def tested() -> Iterator[int]:
    assert (yield 1) is None, (yield 2)
    if (sent := (yield 4)) is None:
        print(sent)
    (dropped := (yield 5))
    print(dropped)
    x = yield 9
    print(x, (yield 6), [(yield 7)], not (yield 8))


for n in matched(1):
    print(n)
for n in tested():
    print(n)
