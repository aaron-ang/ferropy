class Huge:
    def __index__(self) -> int:
        return 2**1100


def main() -> None:
    print("start")
    print(float(Huge()))
    print("not reached")


main()
