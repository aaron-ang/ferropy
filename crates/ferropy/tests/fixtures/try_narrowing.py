def close(names: list[str], key: int) -> None:
    found: str | None = None
    try:
        if key < 9:
            found = names[key]
        print(f"{key}")
    except IndexError:
        found = None
        print(found)
    finally:
        if found is not None:
            print(found + "?")
    if found is not None:
        print(found + "!")


def loop(names: list[str]) -> int:
    best: str | None = None
    failures = 0
    for name in names:
        value: int | None = None
        try:
            print(f"<{name}>")
            value = 60 // len(name)
            if value > 5:
                continue
            if best is None or name > best:
                best = name
        except ZeroDivisionError:
            failures += 1
            print("failed")
        finally:
            if best is not None:
                print(best + "?")
        if value is not None:
            print(value + 1)
    if failures > 0:
        print(failures)
    return failures


close(["a", "b"], 1)
close(["a", "b"], 5)
close(["a", "b"], 10)
print(loop(["", "a", "bbbbbbbbbbbbbbbbbbb", "ab"]))


def totals(count: int) -> int:
    total = 0.0
    try:
        for step in [0.5, 1.5]:
            total += step
        return 1 // count
    finally:
        print(total)


print(totals(1))
try:
    totals(0)
except ZeroDivisionError:
    print("escaped")
