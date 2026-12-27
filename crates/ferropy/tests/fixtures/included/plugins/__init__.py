from shared import frame

print("plugins")


def package() -> str:
    return "package"


def caller() -> str:
    return frame()
