class Failing:
    def __add__(self, other: int) -> int:
        raise ValueError("no sum")


print(Failing() + 1)
