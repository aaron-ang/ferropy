import sys
from types import ModuleType


class Lazy(ModuleType):
    def __init__(self, name: str) -> None:
        super().__init__(name)
        self.label = name


sys.modules[__name__] = Lazy(__name__)
