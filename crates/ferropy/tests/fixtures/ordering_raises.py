class Failing:
    def __lt__(self, other: int) -> bool:
        raise ValueError("no order")


print(Failing() < 1)
