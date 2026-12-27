from ferropy import export


def helper(x: int) -> int:
    return x + 1


alias = helper
before = helper(1)
table = {"helper": helper}
items = [helper]


@export
def run(x: int) -> int:
    return alias(x)


exported = run


@export
def same() -> bool:
    return alias is helper


@export
def defaults(x: int, *, function: object = helper) -> bool:
    return function is helper and x == 0


@export
def containers() -> bool:
    return table["helper"] is helper and items[0] is helper and items.count(helper) == 1


@export
def recursive(n: int) -> object:
    if n == 0:
        return recursive
    return recursive(n - 1)


@export
def first() -> int:
    return before


def \
    continued(x: int) -> int: return x * 2


pair = (continued, continued)


@export
def paired() -> bool:
    return pair[0] is continued and pair[1] is continued
