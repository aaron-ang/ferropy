import config


def value() -> int:
    return config.SCALE + 1


print("left", config.NAME)
