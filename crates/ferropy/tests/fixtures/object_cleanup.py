class Resource:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("del", self.name)

    def fail(self) -> None:
        raise ValueError(self.name)


def local(fail: bool) -> int:
    r = Resource("local")
    try:
        if fail:
            r.fail()
        return 1
    except ValueError:
        print("handler")
        return 2
    finally:
        print("finally", r.name)


def swap() -> None:
    r = Resource("one")
    try:
        r = Resource("two")
        r.fail()
    except ValueError as error:
        print("caught", error, r.name)
    print("end", r.name)


def loop() -> None:
    for n in range(3):
        r = Resource(str(n))
        try:
            if n == 1:
                continue
            if n == 2:
                break
            print("body", r.name)
        finally:
            print("fin", r.name)
    print("left")


class Quiet:
    def __init__(self) -> None:
        self.n: int | None = None

    def __del__(self) -> None:
        try:
            raise ValueError("inside")
        except ValueError as error:
            print("quiet", error)

    def held(self) -> int | None:
        return self.n

    def fill(self, fail: bool) -> int | None:
        self.n = 3
        try:
            if fail:
                raise ValueError("no")
            self.n = 4
        except ValueError:
            pass
        return self.held()


print(local(True))
print(local(False))
swap()
loop()
q = Quiet()
print(q.fill(True), q.fill(False))
del q
print("end")
