class Failing:
    def __iadd__(self, other: int) -> "Failing":
        raise ValueError("no sum")


failing = Failing()
failing += 1
