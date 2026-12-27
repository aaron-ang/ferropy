from collections.abc import Iterator

class E(Exception):
    pass

class Sub(E):
    def __init__(self, n: int) -> None:
        super().__init__(n)
        self.n = n

def f(k: int) -> str:
    try:
        try:
            if k:
                raise ValueError("v")
            raise KeyError("k")
        except ValueError as e:
            return str(e)
        finally:
            print("fin")
    except KeyError as e:
        return str(e)
print(f(0), f(1))

def gen(n: int) -> Iterator[int]:
    for i in range(n):
        try:
            if i % 2:
                raise E(i)
            if i > 1:
                raise KeyError("two")
            yield i
        except E as e:
            print([str(e) for _ in range(2)], e)
        except KeyError as e:
            print("key", e)
        finally:
            print("fin")
for x in gen(4):
    print(x)

def inner() -> None:
    for i in range(3):
        try:
            raise Sub(i) if i else E("e")
        except E as e:
            try:
                if isinstance(e, Sub):
                    print(e.n, f"{e}")
                    continue
                print("plain", e)
            finally:
                print("end")
        except ValueError as e:
            print(e)
inner()

def truth(e: Exception | None) -> None:
    if e:
        print("T", not e, 1 if e else 2)
    else:
        print("F")
truth(None)
truth(ValueError(0))
truth(E())

def same() -> None:
    first: Exception | None = None
    try:
        raise ValueError("s")
    except ValueError:
        for i in range(2):
            try:
                raise
            except ValueError as error:
                print(first is error, error)
                first = error
                error.args = ("changed", i)
        raise
try:
    same()
except ValueError as error:
    print(error)

loop = E()
loop.args = ([loop],)
print(repr(loop), loop)
loop.args = ({1: loop, 2: loop},)
print(repr(loop), loop)
loop.args = ()
