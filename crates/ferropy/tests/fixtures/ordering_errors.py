class Shy:
    def __lt__(self, other: "Shy") -> bool:
        return NotImplemented

    def __gt__(self, other: "Shy") -> bool:
        return NotImplemented


print(Shy() < Shy())
