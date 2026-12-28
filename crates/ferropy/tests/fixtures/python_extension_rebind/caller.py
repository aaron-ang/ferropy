import importlib
import sys

import pkg

print(importlib.reload(sys.modules["pkg.sub"]) is sys.modules["pkg.sub"])
print(pkg.run(3), pkg.sub(3))

del sys.modules["pkg"]
import pkg

importlib.reload(sys.modules["pkg.sub"])
print(pkg.run(3), pkg.sub(3))
