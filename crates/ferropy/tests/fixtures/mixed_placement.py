class Example:
    def native(self, value: int) -> int:
        return value + 1

    def source(self, value):
        return value

def native(value: int) -> int:
    return value + 1

print(Example().native(native(1)))
