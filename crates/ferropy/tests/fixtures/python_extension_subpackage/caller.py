import os
import sys

import pkg
import pkg.sub.mod

print(pkg.total(2), pkg.scale(2), pkg.sc(2), pkg.twice(2), pkg.Point(4).x)
print(pkg.sub.mod.twice(1), pkg.sub.mod.__name__, pkg.sub.mod.__package__, pkg.sub.__name__)
print(sys.modules["pkg.sub.mod"] is pkg.sub.mod, pkg.sub.mod.core is pkg.core)
print([os.path.basename(path) for path in pkg.__path__], pkg.__package__, pkg.__spec__.parent)
print(sorted(name for name in sys.modules if name.startswith("pkg")))
print(hasattr(pkg.core, "_hidden"))
