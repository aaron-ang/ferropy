from abc import ABC, abstractmethod
from functools import cached_property
from typing import final


class Temperature:
    def __init__(self, celsius: float) -> None:
        self._celsius = celsius
        self.history: list[float] = []

    @property
    def celsius(self) -> float:
        return self._celsius

    @celsius.setter
    def celsius(self, value: float) -> None:
        self.history.append(self._celsius)
        self._celsius = value

    @celsius.deleter
    def celsius(self) -> None:
        self._celsius = 0.0

    @cached_property
    def doubled(self) -> float:
        return self._celsius * 2

    @(staticmethod)
    def scale(value: float) -> float:
        return value * 10

    @classmethod
    def boiling(cls) -> "Temperature":
        return cls(100.0)


class Shape(ABC):
    @abstractmethod
    def area(self) -> float:
        return 0.0


class Gauge:
    def __init__(self) -> None:
        self._level = 1

    @property
    def level(self) -> int:
        return self._level

    @level.getter
    def level(self) -> int:
        return self._level + 1


class Dial(Gauge):
    @Gauge.level.getter
    def level(self) -> int:
        return self._level + 2


class Ruler(ABC):
    @property
    @abstractmethod
    def size(self) -> float:
        return 0.0


class Meter(Ruler):
    @property
    def size(self) -> float:
        return 2.5


class Square(Shape):
    def __init__(self, side: float) -> None:
        self.side = side

    def area(self) -> float:
        return self.side * self.side

    @final
    def describe(self) -> str:
        return f"square {self.side}"
