class Item:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("del", self.name)


class Maker:
    def __enter__(self) -> Item:
        return Item("entered")

    def __exit__(self, *args: object) -> None:
        print("exit")

    def __del__(self) -> None:
        print("del maker")


def run() -> None:
    with Maker():
        print("body")
    print("next")
    with Maker() as item:
        print("body", item.name)
        item = Item("second")
        print("replaced")
    print("after")


run()
print("end")
