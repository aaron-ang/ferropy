class Solo:
    def __add__(self, other: "Solo") -> int:
        return NotImplemented


print(Solo() + Solo())
