events: list[int] = []


def record(value: int) -> int:
    events.append(value)
    return value


for value in [0, 2]:
    if value and record(3):
        print("and")
    if value or record(4):
        print("or")
    if value and "yes":
        print("text")
    if value or []:
        print("list")
    print(not (value and record(5)))
    choice = 10 if value or record(7) else 20
    print(choice)
    while value and record(6):
        value = 0
    print(True and (False or True))
xs: list[int] = [True]
alias = xs
if isinstance(xs[0], bool):
    alias[0] = 5
    if xs[0] and record(8):
        print("aliased")
    alias[0] = 0
    if xs[0] or record(9):
        print("zero")
print(events)
