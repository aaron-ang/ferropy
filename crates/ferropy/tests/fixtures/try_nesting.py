from collections.abc import Iterator


def once(kind: int) -> list[int]:
    try:
        items = [kind]
        if kind == 1:
            raise ValueError
    except ValueError:
        items = [0]
    return items


def in_loop(limit: int) -> int:
    total = 0
    for n in range(limit):
        try:
            half = 10 // n
        except ZeroDivisionError:
            half = 100
        total += half
    return total


def captured(kind: int) -> int:
    try:
        if kind:
            raise ValueError
        count = 1
    except ValueError:
        count = 2

    def read() -> int:
        return count

    count = count + 5
    return read()


def captured_error(kind: int) -> str:
    try:
        raise ValueError("cap")
    except ValueError as error:
        text = f"{error}"

    def read() -> str:
        return text

    return read()


def defines(kind: int) -> int:
    try:

        def inner(n: int) -> int:
            if n > 3:
                raise ValueError("big")
            return n

        return inner(kind)
    except ValueError:

        def inner2(n: int) -> int:
            return -n

        return inner2(kind)


def final_defines(kind: int) -> int:
    out = 0
    try:
        out = 10 // kind
    except ZeroDivisionError:
        out = 5
    finally:

        def inner(n: int) -> int:
            return n + kind

        out = inner(out)
    return out


def lazy(items: list[int]) -> Iterator[int]:
    try:
        return (10 // n for n in items)
    finally:
        items.append(5)


def params(items: list[str], text: str) -> str:
    try:
        text = text + items[1]
        return text
    except IndexError:
        items.append(text)
        return items[-1]
    finally:
        items.append(text)
        print(items, text)


def narrowed(value: int | None) -> int:
    try:
        if value is None:
            raise TypeError("none")
        return value + 1
    except TypeError:
        value = 7
    return value


def big(n: int) -> int:
    try:
        while n > 0:
            for k in range(n):
                if k == 5:
                    raise OverflowError
            n -= 1
        else_ = 1
    except OverflowError:
        return n
    return else_


def nested_finally(n: int) -> int:
    for k in range(5):
        try:
            try:
                if k == n:
                    break
                if k == 1:
                    continue
                if n == 7:
                    return 7
            finally:
                print("a", k)
                try:
                    if k == 2:
                        raise ValueError
                except ValueError:
                    print("v")
                finally:
                    print("b", k)
        finally:
            print("c", k)
    return n


print(once(0), once(1), in_loop(4), captured(0), captured(1), captured_error(1))
print(defines(1), defines(5), final_defines(0), final_defines(3))
values = [1, 2]
print([n for n in lazy(values)], values)
print(params(["a", "b"], "t"), params(["a"], "u"), narrowed(None), narrowed(3), big(3), big(9))
print(nested_finally(0), nested_finally(3), nested_finally(7), nested_finally(9))
xs = [3, 1]
try:
    ys = xs
    xs = [n for n in xs if 1 // (n - 1) or True]
except ZeroDivisionError:
    print(xs)
try:
    def late() -> int:
        return 4 // len(xs)
    print(late())
finally:
    zs = xs
    print(zs)


def f(n: int) -> str:
    x = "a"
    try:
        y = x + "b"
        if n:
            raise ValueError(y)
        z = y
    except (ValueError, TypeError):
        pass
    else:
        return z + y
    finally:
        try:
            print(x)
        finally:
            x = "q"
            print(x)
    return x


def g(n: int) -> None:
    try:
        if n:
            return
        pass
    finally:
        print("g", n)


def h(n: int) -> int:
    while True:
        n += 1
        try:
            if n > 5:
                return n
        except ValueError:
            pass


def deleted(n: int) -> str:
    s = "s"
    try:
        del s
        if n:
            raise KeyError
        s = "t"
    except KeyError:
        s = "u"
    finally:
        print("d")
    return s


def shadow(items: list[int]) -> list[int]:
    for item in items:
        try:
            raise ValueError(item)
        except ValueError as item2:
            print(item2)
    return [item for item in items]


print(f(0), f(1), g(0), g(1), h(2), deleted(0), deleted(1), shadow([1, 2]))
for name in ["a", "b"]:
    try:
        raise ValueError(name)
    except ValueError as e:
        def show(x: str = f"{e}") -> None:
            print(x)
        show()
try:
    raise ValueError("outer")
except ValueError as e:
    def takes(e: int) -> int:
        return e + 1
    print(takes(3), [e for e in range(2)], e)
    e = "text"
    print(e)
    try:
        raise KeyError("in")
    except KeyError as e:
        print(e)
