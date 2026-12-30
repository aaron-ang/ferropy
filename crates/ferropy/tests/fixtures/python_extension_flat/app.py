import helpers
import shared

print("app runs", __name__, __package__)


def run() -> int:
    return helpers.helper() + shared.VALUE
