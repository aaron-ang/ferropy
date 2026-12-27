class Exit(ValueError, SystemExit):
    pass


class Malformed(ValueError, SyntaxError):
    pass


class Coded(Exception):
    def __init__(self, code: int) -> None:
        super().__init__(code, "coded")
        self.code = code


class Both(ValueError, Coded):
    pass


class Explicit(ValueError, Coded):
    def __init__(self) -> None:
        ValueError.__init__(self, 1)
        super().__init__(2)


class Lookup(AttributeError, KeyError):
    pass


print(Exit(3).code, Exit().code, str(Malformed("text")), str(Lookup("key")))
print(repr(Both(4)), Both(4).code, repr(Explicit()), Explicit().code)
