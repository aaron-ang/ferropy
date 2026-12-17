import queue
from utils import helpers
import shared
import lib

def untyped(x):
    return x

class Config:
    import settings

VALUE = "entry"
if __name__ == "__main__":
    print(queue.NAME, untyped(helpers.VALUE), shared.entry())
    print(Config.settings.NAME, lib.NAMES)
