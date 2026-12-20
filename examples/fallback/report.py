import json
import sys


def square(value: int) -> int:
    return value * value


def summarize(arguments):
    return {
        "arguments": arguments,
        "project": "Ferropy",
        "squares": [square(value) for value in range(6)],
    }


print(json.dumps(summarize(sys.argv[1:]), sort_keys=True))
