from typing import overload


class P:
    def __str__(self) -> str:
        return "p"

    def __eq__(self, o: object) -> bool:
        return True

    def __hash__(self) -> int:
        return 1


@overload
def conv(x: int) -> str: ...
@overload
def conv(x: P) -> P: ...
def conv(x: object) -> object:
    if isinstance(x, P):
        return x
    return str(x)


print(conv(1), conv(P()), conv(P()) == conv(P()), len(conv(12)), {conv(P())} == {P()})
