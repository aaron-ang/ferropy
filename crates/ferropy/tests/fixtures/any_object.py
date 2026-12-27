def anything(x: object) -> str:
    if x is None:
        return "none"
    if isinstance(x, int):
        return f"int {x + 1}"
    if not isinstance(x, str):
        return "other " + str(x)
    return x + "!"


print(anything(None), anything(1), anything("a"), anything([1, 2]), anything(2.5))
vals: list[object] = [1, "a", None, (1, 2)]
print(vals, [anything(x) for x in vals], vals[0] == 1)


def pick(flag: bool) -> object:
    return 1 if flag else "x"


print(pick(True), pick(False) == "x")
o: object = 5
o = "s"
print(o)
print("yes" if o else "no", not o)
