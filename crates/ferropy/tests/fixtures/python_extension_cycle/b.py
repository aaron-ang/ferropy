import a


def fb() -> int:
    return 2


def use() -> int:
    return a.fa() + fb()
