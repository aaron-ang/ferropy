class Number:
    def __enter__(self) -> int:
        print("enter number")
        return 7

    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: object) -> None:
        print("exit number", error is None)


class Flag:
    def __enter__(self) -> bool:
        return True

    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: object) -> None:
        print("exit flag")


class Ratio:
    def __enter__(self) -> float:
        return 0.5

    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: object) -> None:
        print("exit ratio")


class Pair:
    def __enter__(self) -> tuple[int, str]:
        return (3, "s")

    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: object) -> None:
        print("exit pair")


class Flaky:
    def __enter__(self) -> int:
        return 1

    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: object) -> bool:
        print("exit flaky", error is None)
        return True


def number_names() -> int:
    with Number() as n:
        total = n + 1
    return total + n


def flag_then_ratio() -> str:
    with Flag() as flag, Ratio() as ratio:
        label = "on" if flag else "off"
    return label + str(ratio)


def tuple_target() -> int:
    with Pair() as (count, text):
        total = count + len(text)
    return total


def tuple_in_list() -> str:
    with Pair() as [count, text]:
        pass
    return text * count


def names_before_suppressed() -> int:
    value = 1
    with Flaky() as seed:
        value = seed + 1
        raise ValueError("suppressed")
    return value


print(number_names())
print(flag_then_ratio())
print(tuple_target())
print(tuple_in_list())
print(names_before_suppressed())
