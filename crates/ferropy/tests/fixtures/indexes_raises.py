class Huge:
    def __index__(self) -> int:
        return 2**70


def main() -> None:
    print("start")
    print("ab" * Huge())
    print("not reached")


main()
