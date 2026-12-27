class Resource:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("release", self.name)


class Holding(Exception):
    def __init__(self, resource: Resource) -> None:
        super().__init__("holding")
        self.resource = resource


class Noisy(Exception):
    def __init__(self, name: str) -> None:
        super().__init__(name)
        self.name = name

    def __del__(self) -> None:
        print("del", self.name)


def handle() -> None:
    try:
        raise Holding(Resource("a"))
    except Holding as error:
        print("in", error.resource.name)
    print("after")
    for i in range(2):
        try:
            raise Noisy(str(i))
        except Noisy as error:
            print("caught", error)
            if i == 1:
                break
            continue
    print("end")
    try:
        raise Noisy("unnamed") from Noisy("cause")
    except Noisy:
        print("no name")
    print("last")


handle()
for i in range(3):
    try:
        raise Noisy("module" + str(i))
    except Noisy as error:
        print("caught", error)
        if i == 1:
            break
        print("on")
print("done")


def leave() -> int:
    try:
        raise Noisy("return")
    except Noisy as error:
        return len(error.name)


print(leave())
try:
    try:
        raise Noisy("1")
    except Noisy as error:
        raise Noisy("2") from error
except Noisy as error:
    print(error, error.__cause__)
print("x")
