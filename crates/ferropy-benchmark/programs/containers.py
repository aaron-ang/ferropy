def histogram(n: int) -> dict[int, int]:
    values: list[int] = []
    for i in range(n):
        values.append(i * 7919 % 1000)
    counts: dict[int, int] = {}
    for value in values:
        counts[value] = counts.get(value, 0) + 1
    return counts


if __name__ == "__main__":
    counts = histogram(8000000)
    print(len(counts), counts[0], counts[999])
