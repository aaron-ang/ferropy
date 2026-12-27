from collections.abc import Callable


def divide(a: int, b: int) -> int:
    try:
        return a // b
    except ZeroDivisionError as error:
        print("caught", len(str(error)) > 0)
        return -1


def describe(kind: int) -> str:
    try:
        if kind == 0:
            raise ValueError("bad value")
        if kind == 1:
            raise KeyError("missing")
        if kind == 2:
            raise OSError
        if kind == 3:
            raise IndexError(4)
        items = [1, 2]
        print(items[kind])
    except ValueError as error:
        return f"value {error}"
    except (KeyError, IndexError) as error:
        if isinstance(error, KeyError):
            return "key " + str(error)
        if isinstance(error, (OSError, LookupError)):
            return "index " + str(error)
        return "never"
    except Exception as error:
        return f"other [{error!s:>4}]"
    else:
        return "none"


def clauses(kind: int) -> str:
    steps = ""
    try:
        steps += "t"
        if kind == 1:
            raise ValueError("one")
        if kind == 2:
            raise TypeError("two")
        steps += "T"
    except ValueError:
        steps += "e"
    else:
        steps += "l"
        if kind == 3:
            return steps + "r"
    finally:
        steps += "f"
        print("finally", kind, steps)
    return steps


def loops(limit: int) -> list[str]:
    steps: list[str] = []
    for number in range(limit):
        try:
            if number % 5 == 0:
                continue
            if number == 13:
                break
            if number % 3 == 0:
                raise ValueError(f"{number}")
            steps.append(f"run {number}")
        except ValueError as error:
            if number == 6:
                continue
            steps.append(f"catch {error}")
        finally:
            steps.append(f"end {number}")
        steps.append("after")
    return steps


def nested(kind: int) -> str:
    out = ""
    try:
        try:
            if kind == 0:
                raise KeyError("inner")
            if kind == 1:
                raise ValueError("outer")
            if kind == 2:
                return "returned " + out
        except KeyError as error:
            out += f"in {error};"
            raise RuntimeError("replaced") from error
        finally:
            out += "f1;"
            print("inner finally", kind)
    except ValueError as error:
        out += f"out {error};"
    except RuntimeError as error:
        out += f"run {error};"
        try:
            raise TypeError("deep")
        except TypeError as deep:
            out += f"{deep} in {error};"
    finally:
        out += "f2;"
        print("outer finally", out)
    return out


def reraise(kind: int) -> None:
    try:
        raise LookupError("again")
    except LookupError as error:
        if kind == 0:
            raise
        raise error


def override(kind: int) -> int:
    for number in range(3):
        try:
            if kind == 0:
                raise ValueError("lost")
            if kind == 1:
                return 1
        finally:
            if kind < 2:
                break
    return 6


def generator_body(limit: int) -> list[int]:
    kept: list[int] = []
    for number in (10 // n for n in range(-1, limit)):
        try:
            kept.append(number)
            if number > 4:
                raise ValueError
            if number == 3:
                break
        except ValueError:
            continue
    return kept


def closures(text: str) -> tuple[int, str]:
    total = [0]

    def add(value: str) -> None:
        try:
            if value == "x":
                raise ValueError("x")
            total.append(len(value))
        except ValueError as error:
            total.append(-1)
            print(error)

    for part in ["a", "bcd", text]:
        add(part)

    try:
        if total[-1] < 0:
            raise RuntimeError("negative")
        shown = str(total)
    except RuntimeError as error:
        shown = str([f"{error}{n}" for n in range(2)])
    return total[1], shown


def apply(action: Callable[[int], int], value: int) -> int:
    try:
        return action(value)
    except (ArithmeticError, ValueError):
        return 0


def while_loop() -> int:
    count = 0
    while True:
        try:
            count += 1
            if count < 4:
                continue
            raise IndexError
        except LookupError:
            break
    return count


for a, b in [(7, 2), (1, 0)]:
    print(divide(a, b))
for kind in range(-1, 5):
    print(describe(kind))
for kind in range(4):
    try:
        print(clauses(kind))
    except TypeError as error:
        print("escaped", error)
print(loops(8))
print(loops(20))
for kind in range(4):
    print(nested(kind))
for kind in range(2):
    try:
        reraise(kind)
    except LookupError as error:
        print("reraised", error)
for kind in range(3):
    print(override(kind))
try:
    print(generator_body(6))
except ZeroDivisionError:
    print("division")
print(closures("x"), closures("yz"))
print(apply(lambda n: 1 // n, 0), apply(lambda n: 1 // n, 1))
print(while_loop())

unique = {1}
try:
    unique.update(6 // (3 - n) for n in range(5))
except ZeroDivisionError:
    print(sorted(unique))
try:
    print("module")
finally:
    print("end")
try:
    raise ValueError("first")
except ValueError:
    try:
        raise KeyError("second")
    except KeyError:
        print("second")
    try:
        raise
    except ValueError as error:
        print(error)
finally:
    print("last")
