def update(xs: list[int], table: dict[str, int], n: int) -> int:
    xs.append(n)
    table["count"] = len(xs)
    return n


def inspect(n: int, text: str, maybe: int | None) -> bool:
    print(text, n)
    return maybe is None or n > 0


def forward(n: int, maybe: int | None) -> bool:
    return inspect(n, "forward", maybe)
