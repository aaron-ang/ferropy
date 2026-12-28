import sys

import app

print(app.value(), sys.modules["ns"].__spec__.submodule_search_locations is not None)
print(sys.modules["ns.deep"].__package__, sys.modules["ns"].deep is sys.modules["ns.deep"])
