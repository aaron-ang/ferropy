class Plugin:
    registry: list[str] = []
    total = 0

    def __init__(self) -> None:
        self.setup()

    def setup(self) -> None:
        self.registry.append("plugin")

    @classmethod
    def create(cls) -> "Plugin":
        return cls()

    @staticmethod
    def helper(n: int) -> int:
        return n + 1

    def run(self, items: list[int]) -> int:
        weights = [self.weight() * item for item in items]
        return weights[-1] + self.helper(1)

    def weight(self) -> int:
        return 1


class Fancy(Plugin):
    def setup(self) -> None:
        super().setup()
        self.registry.append("fancy")

    @staticmethod
    def helper(n: int) -> int:
        return n + 100

    def weight(self) -> int:
        return 5


p = Plugin.create()
f = Fancy.create()
print(Plugin.registry, Fancy.registry)
print(p.run([1, 2]), f.run([3]), Fancy().weight())
print(p.helper(1), f.helper(1), f.weight())
