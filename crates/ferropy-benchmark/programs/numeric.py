def collatz_steps(limit: int) -> int:
    total = 0
    for n in range(1, limit):
        x = n
        while x != 1:
            if x % 2 == 0:
                x = x // 2
            else:
                x = 3 * x + 1
            total += 1
    return total


if __name__ == "__main__":
    print(collatz_steps(1000000))
