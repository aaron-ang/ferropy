class Own(Exception):
    def __repr__(self) -> str:
        return f"Own({self.args!r})"


def show(value: object) -> None:
    try:
        print(repr(value))
    except RuntimeError as error:
        print(repr(error)[:14])


def cycles() -> None:
    e = ValueError()
    g = ExceptionGroup("g", (e,))
    e.args = (g,)
    show(g)
    show(e)
    show(g.exceptions)
    show([g])
    e.args = (g, 1)
    show(g)
    show(e)
    e.args = ([g],)
    show(g)
    e.args = ({"k": g.exceptions},)
    show(g)

    a = ValueError()
    inner = ExceptionGroup("inner", (a,))
    outer = ExceptionGroup("outer", [inner, TypeError(2)])
    a.args = (outer,)
    show(outer)
    show(inner)

    b = ValueError()
    m = ExceptionGroup("m", [b])
    b.args = (m,)
    show(m)
    b.args = (m.exceptions,)
    show(m)
    m.args = ("m", ())
    show(m)

    shared = (KeyError(1), KeyError(2))
    show(ExceptionGroup("s", (ExceptionGroup("x", shared), ExceptionGroup("y", shared))))
    h = KeyError()
    held = (h,)
    k = ExceptionGroup("k", held)
    h.args = (held,)
    show(k)
    show(held)

    own = Own()
    g = ExceptionGroup("own", (own,))
    own.args = (g,)
    show(g)
    show(own)


def replaced_arguments() -> None:
    g = ExceptionGroup("g", [ValueError()])
    g.args = ("replacement", [], None)
    show(g)
    g.args = ("replacement", [])
    show(g)
    g.args = ("replacement", (1,))
    show(g)
    g.args = ("replacement",)
    show(g)
    t = ExceptionGroup("t", (ValueError(),))
    t.args = ("x", [])
    show(t)


cycles()
replaced_arguments()
