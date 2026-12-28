from derived import Derived


def make(name: str) -> Derived:
    return Derived(name, 3)


def describe(value: Derived) -> str:
    return value.label()
