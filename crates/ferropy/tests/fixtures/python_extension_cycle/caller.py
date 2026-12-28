import sys

import app

print(app.run())
import a
import b

print(a.get(), b.use(), sorted(name for name in sys.modules if name in {"a", "b"}))
