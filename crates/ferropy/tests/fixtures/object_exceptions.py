from typing import NoReturn, Never


def number(text: str) -> int:
    if text not in ("5", "12"):
        raise ValueError(f"not a number: {text}")
    return 5 if text == "5" else 12


class Account:
    opened = 0

    def __init__(self, name: str, balance: int) -> None:
        self.name = name
        if balance < 0:
            raise ValueError(f"negative balance for {name}")
        self.balance = balance
        Account.opened += 1

    def withdraw(self, amount: int) -> int:
        if amount > self.balance:
            raise ValueError("insufficient funds")
        self.balance -= amount
        return self.balance

    def attempt(self, amounts: list[int]) -> int:
        done = 0
        for amount in amounts:
            try:
                self.withdraw(amount)
            except ValueError as error:
                print(self.name, error)
                continue
            else:
                done += 1
            finally:
                print("tried", amount, self.balance)
        return done

    def guarded(self, amount: int) -> str:
        try:
            return str(self.withdraw(amount))
        except ValueError:
            return "refused"
        finally:
            self.balance += 1

    @property
    def half(self) -> int:
        if self.balance % 2:
            raise ArithmeticError("odd balance")
        return self.balance // 2

    @staticmethod
    def parse(text: str) -> "Account":
        try:
            value = number(text)
        except ValueError:
            value = 0
        return Account(text, value)

    @classmethod
    def many(cls, count: int) -> "list[Account]":
        if count > 3:
            raise RuntimeError("too many")
        return [cls(str(n), n) for n in range(count)]


class Loader:
    def __init__(self, text: str) -> None:
        self.size = 0
        try:
            self.value = number(text)
        except ValueError:
            self.value = -1
            self.size = 1
        finally:
            self.size += 10

    def total(self) -> int:
        return self.value + self.size


class Partial:
    def __init__(self, fail: bool) -> None:
        self.first = 1
        if fail:
            raise KeyError("fail")
        self.second = 2


class Lazy:
    value: int

    def read(self) -> int:
        try:
            return self.value
        except AttributeError as error:
            print("missing", error)
            self.value = 7
        return self.value


def make(balance: int) -> Account | None:
    account: Account | None = None
    try:
        account = Account("x", balance)
    except ValueError as error:
        print("caught", error)
    return account


a = Account("a", 10)
print(a.attempt([3, 20, 4, 5]))
print(a.balance, a.guarded(1), a.balance, a.guarded(100), a.balance)
for _ in range(2):
    try:
        print(a.half)
    except ArithmeticError as error:
        print(error)
    a.balance += 1
print(make(-1) is None, make(1) is not None, Account.opened)
print(Account.parse("12").balance, Account.parse("zz").balance)
try:
    Account.many(4)
except RuntimeError as error:
    print(error)
print(len(Account.many(3)), Account.opened)
print(Loader("5").total(), Loader("q").total())
for n in range(2):
    try:
        p = Partial(n == 0)
        print(p.first, p.second)
    except KeyError as error:
        print("key", error)
    print("after")
lazy = Lazy()
print(lazy.read(), lazy.read())


class Box:
    limit = 3

    def __init__(self, items: list[int]) -> None:
        self.items = items
        self._size = len(items)
        self.log: list[str] = []

    def die(self, why: str) -> NoReturn:
        self.log.append(why)
        raise RuntimeError(why)

    @classmethod
    def never(cls) -> Never:
        raise TypeError(str(cls.limit))

    @staticmethod
    def stop(n: int) -> NoReturn:
        raise IndexError(n)

    def pick(self, n: int) -> int:
        if n < 0:
            self.die("neg")
        if n == 50:
            Box.never()
        if n == 60:
            Box.stop(n)
        return self.items[n]

    @property
    def size(self) -> int:
        try:
            return self._size
        finally:
            self.log.append("size")

    @size.setter
    def size(self, value: int) -> None:
        if value > self.limit:
            raise ValueError("too big") from KeyError("k")
        self._size = value

    def resize(self, value: int) -> None:
        try:
            self.size = value
        finally:
            print("size", self.size)

    @size.deleter
    def size(self) -> None:
        raise AttributeError("fixed")

    def wrap(self, n: int) -> int:
        try:
            return self.pick(n)
        except RuntimeError as error:
            self.log.append(str(error))
            raise
        except (TypeError, IndexError) as error:
            raise ValueError("wrapped") from error

    def total(self) -> int:
        try:
            return max(self.pick(n) for n in range(len(self.items) + 1))
        except IndexError:
            return -max(x * self.limit for x in self.items)

    def nested(self) -> int:
        count = 0

        while True:
            try:
                count += 1
                self._size += self.pick(0)
                if count >= 4:
                    break
            finally:
                self.log.append(str(count))
        return self._size


b = Box([1, 2, 3])
for n in [0, 9, -1, 50, 60]:
    try:
        print(b.wrap(n))
    except RuntimeError as error:
        print("rt", error)
    except ValueError as error:
        print("v", error)
print(b.log, b.total(), b.nested(), b.log)
try:
    b.resize(9)
except ValueError as error:
    print(error)
b.resize(2)
try:
    del b.size
except AttributeError as error:
    print(error)
c = Box([5])
try:
    c.items = [6]
    c.pick(4)
except IndexError:
    print(c.items)
try:
    del c.items
    print(c.items)
except AttributeError as error:
    print(error)
finally:
    c.items = []
print(c.items)


class Holder:
    def __init__(self) -> None:
        self.m: Holder | None = None
        self.k = 1

    def fail(self) -> None:
        raise ValueError("f")

    def make(self, n: int) -> "Holder | None":
        return Holder() if n else None

    def hold(self, n: int) -> None:
        try:
            self.m = self.make(n)
            if n > 1:
                self.fail()
            self.k += 1
        finally:
            self.show()

    def show(self) -> None:
        made = self.m
        if made is not None:
            print(made.k + 1, self.k)


s = Holder()
s.hold(0)
s.hold(1)
try:
    s.hold(2)
except ValueError:
    print("v", s.k)


class Slotted:
    __slots__ = ("x",)

    def __init__(self) -> None:
        self.x = 1

    def change(self) -> None:
        try:
            self.x = 2
            print("changed")
        finally:
            print(self.x)


Slotted().change()
