from ferropy import native


@native
def fibonacci(count: int) -> list[int]:
    values: list[int] = []
    a, b = 0, 1
    for _ in range(count):
        values.append(a)
        a, b = b, a + b
    return values


@native
def total(values: list[int]) -> int:
    result = 0
    for value in values:
        result += value
    return result


numbers = fibonacci(12)
print("Fibonacci:", numbers)
print("Total:", total(numbers))
large = 10_000_000_000_000_000_000
print("Large integer:", large * large)
