import errors


class Rejected(errors.LibraryError, ValueError):
    def __init__(self, value: int) -> None:
        super().__init__(f"{value} is rejected")
        self.value = value


def check(value: int) -> int:
    if value == 0:
        return 1 // value
    if value < 0:
        raise Rejected(value)
    if value > 9:
        raise errors.LibraryError("too big", value)
    return value


def recover(value: int) -> int:
    try:
        return check(value)
    except Rejected as error:
        return -error.value
