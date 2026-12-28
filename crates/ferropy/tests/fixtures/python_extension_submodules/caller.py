import sys

import pkg

print(type(pkg.lazy).__name__, pkg.lazy is sys.modules["pkg.lazy"], pkg.lazy.label)
print(pkg.ns.deep.NAME, pkg.ns is sys.modules["pkg.ns"])
import pkg.late

print(pkg.read(), pkg.late.NAME, sys.modules["pkg.late"] is pkg.late)
import pkg.extra

print(pkg.extra.NAME)
