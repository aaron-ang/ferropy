import sys

import pkg

del sys.modules["pkg"]
import pkg
import pkg.sub.b

print(pkg.f(), pkg.sub.b.NAME, sys.modules["pkg.sub.b"] is pkg.sub.b)
