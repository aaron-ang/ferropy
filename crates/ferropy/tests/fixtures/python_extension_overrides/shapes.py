from ferropy import export
from typing import override


@export
class Base:
    def name(self) -> str:
        return "base"


@export
class Child(Base):
    @override
    def name(self) -> str:
        return "child " + Base.name(self)
