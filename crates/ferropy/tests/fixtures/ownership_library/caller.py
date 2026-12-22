import libt

xs = [1]
table: dict[str, int] = {}
print(libt.update(xs, table, 2))
print(libt.update(xs, table, True))
print(len(xs), xs[0], xs[1], xs[2], table["count"])
for n in [2, True]:
    print(libt.inspect(n, "native", None))
    print(libt.forward(n, True))
