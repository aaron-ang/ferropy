print("start")
try:
    import libt
except Exception as error:
    print(f"{error.__class__.__name__}: {error}")
import libt

print(libt.tally("x"), libt.tally("x"), libt.type(41, 1), libt.gen(5, 2))
print(libt.describe(True), libt.describe(7), libt.type(True, True))
print(libt.describe(2.5), libt.type(True, 5), libt.type(4, True))
