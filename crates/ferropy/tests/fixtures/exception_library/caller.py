from libt import check, recover

print(check(3), recover(-3))
for value in (-1, 0, 10):
    try:
        check(value)
    except Exception as error:
        kind = next(c for c in type(error).__mro__ if c.__module__ == "builtins")
        name = type(error).__qualname__
        print(name.split(".")[-1], kind.__name__, isinstance(error, ArithmeticError))
        if value:
            print(error)
