def total(xs: list[int], k: int) -> int:
    s = 0
    for x in xs:
        s += x * k
    return s


if __name__ == "__main__":
    xs: list[int] = []
    for i in range(1000000):
        xs.append(i % 1000)
    s = 0
    for k in range(20):
        s += total(xs, k)
    print(s)
