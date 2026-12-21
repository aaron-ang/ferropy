def distinct(n: int) -> int:
    seen: set[int] = set()
    for i in range(n):
        seen.add(i * 7919 % 1000)
    hits = 0
    for i in range(n):
        if i in seen:
            hits += 1
    total = 0
    for value in seen:
        total += value
    return hits + total + len(seen)


if __name__ == "__main__":
    print(distinct(8000000))
