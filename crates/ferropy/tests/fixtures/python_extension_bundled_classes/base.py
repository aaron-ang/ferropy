class Base:
    def __init__(self, name: str) -> None:
        self.name = name

    def label(self) -> str:
        return f"base {self.name}"
