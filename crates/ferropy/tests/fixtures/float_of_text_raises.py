def parse(text: str) -> float:
    return float(text)


def main() -> None:
    total = 0.0
    for text in ["1.5", "2", "x"]:
        total += parse(text)
        print(total)


main()
