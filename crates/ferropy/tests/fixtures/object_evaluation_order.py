class S:
    count = 0

    def __init__(self) -> None:
        self.x = 1
        self.items: list[int] = [10, 20, 30, 40, 50]
        self.name = "n"
        self.big = 1000000000000000000000000000000
        self.d = {"a": 1}

    def bump(self) -> int:
        self.x += 1
        self.items = [self.x, 7, 8, 9]
        self.name += "+"
        self.big += 1
        S.count += 1
        self.d["a"] += 1
        return self.x

    def go(self) -> None:
        print(self.x, self.bump(), self.x)
        print(self.x + self.bump() + self.x)
        print([self.x, self.bump(), self.x], (self.name, self.bump(), self.name))
        print(self.x < self.bump(), self.big == self.bump(), self.big)
        print(f"{self.x} {self.bump()} {self.x} {self.name} {self.bump()} {self.name}")
        print(self.items[self.bump() % 3], self.items)
        print(join(self.name, self.bump(), self.name))
        print(join(b=self.bump(), a=self.name, c=self.name))
        print(size(self.items, self.bump()), len(self.items) + self.bump() + len(self.items))
        print({"k": self.x, "l": self.bump(), "m": self.x})
        for i in self.items:
            self.items = [i]
            print(i, self.items)
        self.x, self.name = self.bump(), str(self.x) + self.name
        print(self.x, self.name)
        self.d["a"] = self.bump() + self.d["a"]
        print(self.d, S.count, S.count + self.bump() + S.count)
        self.x = self.x + self.bump()
        self.x -= self.bump()
        print(self.x)
        print(self.name[self.bump() % 2], self.name * (self.bump() % 3))
        y = self.items
        self.items = [0]
        y.append(1)
        print(y, self.items, self.x if self.bump() else self.x, not self.x)
        print(self.pick(self.x, self.bump()).pick(self.x, self.bump()).x)
        while self.bump() < 60 and self.x > 3:
            if self.x % 7 == 0:
                continue
            if self.x % 11 == 0:
                break
        print(self.x)

    def pick(self, a: int, b: int) -> "S":
        print("pick", a, b)
        return self


def join(a: str, b: int, c: str) -> str:
    return a + str(b) + c


def size(xs: list[int], n: int) -> int:
    return len(xs) * 100 + n


s = S()
s.go()
o = s
s = S()
print(o.x, s.x, join(s.name, s.bump(), s.name), o is s)


def replace(a: S, b: S) -> S:
    a = b
    a.x = 500
    return a


print(replace(o, s) is s, o.x, s.x)


def alias(a: S, b: S) -> int:
    before = a.x
    b.x = 9
    return before + a.x


print(alias(s, s))
