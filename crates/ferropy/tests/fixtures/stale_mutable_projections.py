def replace(table: dict[str, int | str]) -> None:
    table["item"] = "replacement"


def dict_projection(table: dict[str, int | str]) -> int:
    if isinstance(table["item"], int):
        replace(table)
        return table["item"]
    return 0


def list_projection(items: list[int | str]) -> None:
    alias = items
    if isinstance(items[0], int):
        alias[0] = "changed"
        value = items[0]
        print(value)


def optional_projection(items: list[str | None]) -> None:
    alias = items
    if items[0] is not None:
        alias[0] = None
        value = items[0]
        print(value)


def repeated_optional_projection(items: list[int | None]) -> None:
    if items[0] is not None:
        print(items[0] + 1)


list_projection([1])
print(dict_projection({"item": 1}))
optional_projection(["present"])
repeated_optional_projection([1])
