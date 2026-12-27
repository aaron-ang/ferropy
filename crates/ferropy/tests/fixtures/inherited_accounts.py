class Account:
    interest = 1

    def __init__(self, owner: str, balance: int = 0) -> None:
        self.owner = owner
        self.__pin = 7
        self._balance = balance

    @property
    def balance(self) -> int:
        return self._balance

    @balance.setter
    def balance(self, value: int) -> None:
        print("set", value)
        self._balance = value

    def pin(self) -> int:
        return self.__pin

    def deposit(self, amount: int, times: int = 1) -> "Account":
        self.balance += amount * times
        return self

    def __del__(self) -> None:
        print("del account", self.owner)


class Savings(Account):
    interest = 3

    def __init__(self, owner: str) -> None:
        Account.__init__(self, owner, balance=10)
        self.__pin = 9
        self.log: list[str] = []

    def other_pin(self) -> int:
        return self.__pin

    @property
    def balance(self) -> int:
        return self._balance * 2

    @balance.setter
    def balance(self, value: int) -> None:
        print("savings", value)
        self.log.append(str(value))
        self._balance = value

    def deposit(self, amount: int, times: int = 1) -> "Savings":
        super().deposit(amount, times=times)
        self._balance += self.interest
        return self


class Loud(Savings):
    def __del__(self) -> None:
        print("loud", self.owner)
        super().__del__()


def pay(account: Account) -> None:
    account.balance = 5
    account.balance += 1
    account.deposit(2).deposit(3, 2)
    print(account.balance, account.interest, account.pin())
    account.interest = 50
    print(account.interest, Account.interest, Savings.interest)


a = Account("a", 3)
s = Savings("s")
pay(a)
pay(s)
print(s.other_pin(), s.log)
x: Account = Loud("x")
pay(x)
x = a
del a
del x
del s
book: dict[str, Account] = {"one": Savings("in book"), "two": Loud("loud book")}
del book["one"]
print("end")
del book["two"]
