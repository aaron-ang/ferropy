import importlib
import os
import sys

if os.path.exists("ready"):
    os.remove("ready")
try:
    import app
except RuntimeError as error:
    print(error, "app" in sys.modules)
print(importlib.import_module("lib.b").NAME)
del sys.modules["lib.b"]
open("ready", "w").close()
import app

print(app.run(), "app" in sys.modules)
