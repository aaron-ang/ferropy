from typing import override


class Base:
    def name(self) -> str:
        return "base"


class Child(Base):
    @override
    def name(self) -> str:
        return "child " + Base.name(self)
