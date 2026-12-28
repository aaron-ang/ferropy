class Negative:
    def __len__(self) -> int:
        return -1


class Huge:
    def __len__(self) -> int:
        return 2**63


class HugeNegative:
    def __len__(self) -> int:
        return -(2**70)


class Refusal:
    def __bool__(self) -> bool:
        raise KeyError("no truth")


def test(value: Negative | Huge | HugeNegative) -> str:
    try:
        if value:
            return "true"
        return "false"
    except ValueError:
        return "ValueError"
    except OverflowError:
        return "OverflowError"


def main() -> None:
    print(test(Negative()), test(Huge()), test(HugeNegative()))
    try:
        print(bool(Negative()))
    except ValueError:
        print("negative length")
    try:
        print(len(Huge()))
    except OverflowError:
        print("too large")
    print(bool(Refusal()))


main()
