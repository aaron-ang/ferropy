class Base:
    rate = 1

    def scaled(self, value: int = 2) -> int:
        return value * self.rate


def apply(base: Base) -> int:
    return base.scaled()
