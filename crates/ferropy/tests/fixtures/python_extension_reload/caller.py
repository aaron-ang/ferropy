import importlib
import inspect
import linecache
import sys

import app

helpers = sys.modules["helpers"]
print(app.value(), helpers.get(), helpers.COUNT)
print(importlib.reload(helpers) is helpers, helpers.COUNT, helpers.get())
linecache.clearcache()
print(inspect.getsource(helpers.get), end="")
