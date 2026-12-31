class Failure(KeyError):
    def __add__(self, other: object) -> int:
        return 1

    def __iadd__(self, other: object) -> int:
        return 3

    def __lt__(self, other: object) -> bool:
        return True


class Right:
    def __radd__(self, other: object) -> int:
        return 2

    def __gt__(self, other: object) -> bool:
        return False


def binary(error: Exception) -> None:
    print(error + Right())


def base(error: LookupError) -> None:
    print(error + Right())


def ordering(error: Exception) -> None:
    print(error < Right())


for error in [Failure(), ValueError()]:
    binary(error)
    ordering(error)
base(Failure())
