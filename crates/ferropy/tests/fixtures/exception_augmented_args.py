class E(Exception):
    pass


ERR = E("a")


def pick(log: list[str], e: E) -> E:
    log.append("pick")
    return e


def pick_builtin(log: list[str], e: ValueError) -> ValueError:
    log.append("builtin")
    return e


def twice(log: list[str]) -> int:
    log.append("right")
    return 2


def swap(log: list[str], e: E) -> int:
    global ERR
    log.append("swap")
    ERR = E("other")
    e.args = ("changed", 1)
    return 2


def main() -> None:
    global ERR
    log: list[str] = []
    e = E("a")
    pick(log, e).args *= twice(log)
    print(log, e.args)
    log = []
    v = ValueError("v", 1)
    pick_builtin(log, v).args *= twice(log)
    print(log, v.args)
    log = []
    old = ERR
    ERR.args *= swap(log, old)
    print(log, old.args, ERR.args)
    items = [E("i"), E("j")]
    index = 0
    items[index].args *= twice(log)
    print([i.args for i in items])
    f = E("f")
    keep = f
    f.args *= (f := E("new"), 2)[1]
    print(keep.args, f.args)
    q = SystemExit(3)
    q.args *= 0
    print(q.args, q.code)
    pick(log, e).args = (twice(log), 7)
    print(log, e.args)
    try:
        pick(log, e).args *= twice([]) // 0
    except ZeroDivisionError:
        print(log, e.args)


main()
