import worker


def forward(xs: list[int]) -> list[int]:
    return worker.retain(xs)


def grow(xs: list[int]) -> None:
    worker.append(xs)


xs = [1]
alias = forward(xs)
grow(alias)
print(xs, alias)
