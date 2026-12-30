__all__ = ["Shape", "_listed", "visible"]


def visible() -> int:
    return _listed() + hidden()


def hidden() -> int:
    return 1


def _listed() -> int:
    return 2


class Shape:
    def area(self) -> int:
        return 3


class Other:
    pass
