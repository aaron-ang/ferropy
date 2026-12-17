def show(x: int | None = None) -> None:
    print(x)
    if x is not None:
        print(x + 1)


def forward(x: int | None = 5) -> None:
    show(x)


def tagged(x: int | None = True) -> None:
    print(x)


def receive(x: int | None) -> None:
    print(x)


def rebind(x: int | None) -> None:
    if x is None:
        x = False
    print(x)


show()
show(3)
forward()
forward(None)
tagged()
receive(4)
receive(True)
rebind(None)
