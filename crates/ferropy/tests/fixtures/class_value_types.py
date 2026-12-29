from collections.abc import Callable


class A:
    def __init__(self) -> None:
        print("A")


class B:
    pass


class Keys:
    def keys(self) -> list[str]:
        return ["k"]

    def __getitem__(self, key: str) -> int:
        return 1


def reflect(f: Callable[[object], type], x: object) -> type:
    return f(x)


def call(kind: Callable[..., object], *args: object) -> object:
    return kind(*args)


a = A()
print(call(reflect(type, a)) is a)
print(call(reflect(type, {}), Keys()))
Kind = type
b = B()
print(call(type(B), b) is B, call(reflect(Kind, b)) is b)
print(type(type(b)) is type)
