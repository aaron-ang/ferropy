class Solo:
    def __add__(self, other: "Solo") -> "Solo":
        return NotImplemented


item = Solo()
item += Solo()
print(item)
