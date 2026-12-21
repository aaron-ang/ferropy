import table

x = 4


def scaled() -> list[int]:
    return [x * v for v in table.ROWS]


print([x for x in range(x)], x, scaled())
print(table.ROWS, table.SQUARES, table.x)
