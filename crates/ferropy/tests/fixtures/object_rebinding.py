class Connection:
    opened = 0

    def __init__(self, name: str) -> None:
        self.name = name
        Connection.opened += 1

    def __del__(self) -> None:
        print("close", self.name)

    def install(self) -> None:
        global current, installs
        current = self
        installs += 1


connection: Connection | None = None
current: Connection | None = None
pool: list[Connection] = []
installs = 0


def get() -> Connection:
    global connection
    if (found := connection) is None:
        found = connection = Connection("lazy")
    return found


def fill() -> None:
    global pool
    pool += [Connection("p1"), Connection("p2")]


def reset() -> None:
    global connection, pool
    connection = None
    pool = []


def show() -> None:
    if (found := current) is not None:
        print(found.name, installs)


def uninstall() -> None:
    global current
    del current


def scopes() -> list[str]:
    held: Connection | None = None
    names: list[str] = []

    def open(name: str) -> None:
        nonlocal held, names
        held = Connection(name)
        names += [name]

    def shut() -> None:
        nonlocal held
        held = None

    open("a")
    open("b")
    shut()
    print("shut")
    return names


print(get().name, get() is get())
fill()
print(len(pool), Connection.opened)
reset()
print("reset")
show()
Connection("installed").install()
show()
uninstall()
print("uninstalled")
print(scopes())
try:
    show()
except NameError:
    print("name error")


def rebind() -> None:
    held: Connection | None = None

    def change(k: int) -> None:
        nonlocal held
        if k == 0:
            held = None
        else:
            held = Connection("rebound" + str(k))

    for k in range(3):
        change(k)
        print(held is None)


rebind()
