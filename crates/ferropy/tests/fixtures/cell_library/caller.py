import libt

for n in [2, True]:
    print(libt.outer(n), libt.derived(n), libt.passthrough(n))
for maybe in [None, 2, True]:
    print(libt.optional(maybe))
