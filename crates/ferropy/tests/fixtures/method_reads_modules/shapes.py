class Shape:
    def __init__(self, size: int) -> None:
        self.size = size

    def area(self, scale: int = 1) -> int:
        return self.size * self.size * scale

    @staticmethod
    def unit() -> int:
        return 1

    @classmethod
    def square(cls, size: int) -> "Shape":
        return cls(size)
