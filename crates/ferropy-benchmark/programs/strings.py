def build(rows: int) -> int:
    total = 0
    for i in range(rows):
        line = ""
        for j in range(30):
            if j % 3 == 0:
                line = line + "fizz,"
            else:
                line = line + "é,"
        words = line.split(",")
        total += len(line) + len(words)
    return total


if __name__ == "__main__":
    print(build(400000))
