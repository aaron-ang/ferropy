from base import Base


class Derived(Base):
    def __init__(self, name: str, size: int) -> None:
        super().__init__(name)
        self.size = size

    def label(self) -> str:
        return f"derived {super().label()} {self.size}"
