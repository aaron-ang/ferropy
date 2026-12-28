class Item:
    def __init__(self, size: int) -> None:
        self.size = size

    def double(self) -> int:
        return self.size * 2
