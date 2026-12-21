print("start")
try:
    import libt
except Exception as error:
    print(f"{error.__class__.__name__}: {error}")
import libt

print(libt.tally("x"), libt.tally("x"), libt.type(41, 1), libt.gen(5, 2))
print(libt.describe(True), libt.describe(7), libt.type(True, True))
print(libt.describe(2.5), libt.type(True, 5), libt.type(4, True))
print(
    libt.describe_pair(1, None),
    libt.describe_pair(2, 3),
    libt.describe_pair(4, True),
    libt.describe_pair(True, 5),
)
print(libt.descend(4), libt.descend(True), libt.descend(False))
for value in (None, 2, True):
    print(libt.optional(value))
print(libt.scaled(2), libt.scaled(True))
print(libt.apply(lambda n: -n, 5), libt.apply(lambda n: +n, True))
print(libt.relay(lambda n: +n, True), libt.relay(lambda n: -n, 2))
print(libt.doubled(True), libt.doubled(3))
