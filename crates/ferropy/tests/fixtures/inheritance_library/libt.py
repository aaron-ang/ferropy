from base import Base, apply

STEP = 3


class Fast(Base):
    rate = 5

    def scaled(self, value: int = STEP) -> int:
        return super().scaled(value) + STEP


def run(extra: int) -> int:
    return apply(Fast()) + apply(Base()) + extra
