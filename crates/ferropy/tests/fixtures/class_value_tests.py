
class A:
    pass


class B(A):
    x = 1


def f(a: A, c: type[A]) -> str:
    if isinstance(a, c):
        return "yes"
    return "no" + type(a).__name__


def g(k: type[A], c: type[A]) -> str:
    if issubclass(k, c):
        return "yes"
    return "no" + k.__name__


print(f(A(), B), f(B(), A), f(A(), A), g(A, B), g(B, A))
Kinds = tuple[type, ...]


def h(x: int | str, kinds: tuple[type[int], ...]) -> str:
    if isinstance(x, kinds):
        return "in"
    else:
        return "out" + str(x)


print(h(1, ()), h(1, (int,)), h(1, (bool,)), h("s", (int, bool)))
x: object = 3
print(isinstance(x, (int, (str, A))), isinstance(x, ((str, A), float)), issubclass(B, (int, (str, A))))
print(isinstance(int, type), isinstance(A, (int, type)), issubclass(ValueError, Exception), isinstance(ValueError("x"), (OSError, ValueError)))
Text = str
print(isinstance("a", Text), isinstance(3, (Text, A)), issubclass(int, Text))


def every(x: object) -> bool:
    return isinstance(x, object)


print(every(None), every(A), every(1))
