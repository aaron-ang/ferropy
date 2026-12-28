from collections.abc import Callable


class Count:
    def __init__(self, n: int) -> None:
        self.n = n

    def __bool__(self) -> bool:
        print("bool", self.n)
        return self.n > 1

    def __len__(self) -> int:
        return self.n

    def __index__(self) -> int:
        print("index", self.n)
        return self.n

    def __int__(self) -> int:
        return self.n + 10

    def __float__(self) -> float:
        return self.n + 0.5

    def __round__(self) -> int:
        return self.n * 2

    def __format__(self, spec: str) -> str:
        return f"<{self.n}{spec}>"


class Big(Count):
    def __int__(self) -> int:
        return self.n + 1000


def whole(function: Callable[[Count], int], count: Count) -> int:
    return function(count)


def real(function: Callable[[Count], float], count: Count) -> float:
    return function(count)


def test(function: Callable[[Count], bool], count: Count) -> bool:
    return function(count)


def text(function: Callable[[Count, str], str], count: Count) -> str:
    return function(count, "x")


def pair(function: Callable[[Count, Count], complex], a: Count, b: Count) -> complex:
    return function(a, b)


def zeros(function: Callable[[Count], bytes], count: Count) -> bytes:
    return function(count)


def parse(function: Callable[[str, Count], int], base: Count) -> int:
    return function("12", base)


def digits(function: Callable[[float, Count], float], count: Count) -> float:
    return function(1.23456, count)


def pop(function: Callable[[list[int], Count], int], count: Count) -> int:
    return function([10, 20, 30], count)


def find(function: Callable[[bytes, Count, Count, Count], int]) -> int:
    return function(b"abc\x03", Count(3), Count(0), Count(4))


counts = [Count(3), Big(1), Count(2)]
for count in counts:
    print(whole(int, count), whole(len, count), whole(round, count))
    print(real(float, count), test(bool, count), text(format, count))
    print(zeros(bytes, count), digits(round, count))
    print(f"{count} {count:>4}")


print(pair(complex, Count(1), Count(2)))
print(parse(int, Count(3)), pop(list.pop, Count(1)), find(bytes.find))
print([count.n for count in sorted(counts, key=int)])
print([count.n for count in sorted(counts, key=len)])
print([count.n for count in sorted(counts, key=bool)])
print(sorted(["aaa", "b"], key=len), sorted([0, 2, 0], key=bool))
