import helpers
import shared
from ferropy import export

print("app runs", __name__, __package__)


@export
def run() -> int:
    return helpers.helper() + shared.VALUE
