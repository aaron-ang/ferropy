def parse(text: str) -> int:
    return int(text)


def main() -> None:
    total = 0
    for text in ["1", "2", "x"]:
        total += parse(text)
        print(total)


main()
