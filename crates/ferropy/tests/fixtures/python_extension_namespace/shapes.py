from __future__ import annotations

import enum
import sys
from dataclasses import KW_ONLY, InitVar, dataclass
from typing import ClassVar

from ferropy import export

@export
@dataclass
class Account:
    owner: str
    count: ClassVar[int] = 0
    limit: int = 5

    def room(self) -> int:
        return self.limit - self.count


HAS_ACCOUNT = hasattr(sys.modules[__name__], "Account")


@dataclass
class Tagged:
    owner: str
    start: InitVar[int] = 5
    _: KW_ONLY
    balance: int = 0

    def __post_init__(self, start: int) -> None:
        self.balance += start


@enum.global_enum
class Flag(enum.IntFlag):
    RED = 1


def red() -> int:
    return RED  # ty: ignore


@export
def account() -> str:
    return f"{Account('a', 3)} {Account('a', 3).room()}"


@export
def tagged() -> str:
    return repr(Tagged("a", 3, balance=2))


@export
def flag() -> int:
    return red()


@export
def module_name() -> str:
    return sys.modules[__name__].__name__


@export
def module_doc() -> object:
    return __doc__


@export
def during_init() -> bool:
    return HAS_ACCOUNT


@export
def is_registered() -> bool:
    return sys.modules[Account.__module__] is sys.modules[__name__]
