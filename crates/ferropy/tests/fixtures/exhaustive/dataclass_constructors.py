# Creates objects from the defaults of dataclasses, one class for each kind of
# expression. Only module code uses the first class of each pair, and only a
# function uses the second, since native code keeps what each reads differently.
from __future__ import annotations

from dataclasses import dataclass, field


def make(value: int) -> int:
    return value


def fresh() -> int:
    return 5


class Limits:
    high = 7


LIMIT = 3


@dataclass
class LiteralModule:
    a: int = 2
    b: int = field(default=2, kw_only=True)


@dataclass
class LiteralFunction:
    a: int = 2
    b: int = field(default=2, kw_only=True)


@dataclass
class CallModule:
    a: int = make(1)
    b: int = field(default=make(1), kw_only=True)


@dataclass
class CallFunction:
    a: int = make(1)
    b: int = field(default=make(1), kw_only=True)


@dataclass
class VariableModule:
    a: int = LIMIT
    b: int = field(default=LIMIT, kw_only=True)


@dataclass
class VariableFunction:
    a: int = LIMIT
    b: int = field(default=LIMIT, kw_only=True)


@dataclass
class AttributeModule:
    a: int = Limits.high
    b: int = field(default=Limits.high, kw_only=True)


@dataclass
class AttributeFunction:
    a: int = Limits.high
    b: int = field(default=Limits.high, kw_only=True)


@dataclass
class OperatorModule:
    a: int = LIMIT + 1
    b: int = field(default=LIMIT + 1, kw_only=True)


@dataclass
class OperatorFunction:
    a: int = LIMIT + 1
    b: int = field(default=LIMIT + 1, kw_only=True)


@dataclass
class FactoryModule:
    a: int = field(default_factory=fresh)
    b: int = field(default_factory=fresh, kw_only=True)


@dataclass
class FactoryFunction:
    a: int = field(default_factory=fresh)
    b: int = field(default_factory=fresh, kw_only=True)


def literal() -> str:
    return f"{LiteralFunction()} {LiteralFunction(8)} {LiteralFunction(b=9)}"


def call() -> str:
    return f"{CallFunction()} {CallFunction(8)} {CallFunction(b=9)}"


def variable() -> str:
    return f"{VariableFunction()} {VariableFunction(8)} {VariableFunction(b=9)}"


def attribute() -> str:
    return f"{AttributeFunction()} {AttributeFunction(8)} {AttributeFunction(b=9)}"


def operator() -> str:
    return f"{OperatorFunction()} {OperatorFunction(8)} {OperatorFunction(b=9)}"


def factory() -> str:
    return f"{FactoryFunction()} {FactoryFunction(8)} {FactoryFunction(b=9)}"


print(LiteralModule(), LiteralModule(8), LiteralModule(b=9))
print(literal())
print(CallModule(), CallModule(8), CallModule(b=9))
print(call())
print(VariableModule(), VariableModule(8), VariableModule(b=9))
print(variable())
print(AttributeModule(), AttributeModule(8), AttributeModule(b=9))
print(attribute())
print(OperatorModule(), OperatorModule(8), OperatorModule(b=9))
print(operator())
print(FactoryModule(), FactoryModule(8), FactoryModule(b=9))
print(factory())
