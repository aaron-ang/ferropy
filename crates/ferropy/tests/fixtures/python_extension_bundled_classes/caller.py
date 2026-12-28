import pickle
import sys

import app

value = app.make("x")
print(value.label(), app.describe(value), isinstance(value, app.Derived), type(value).__module__)
print(app.Derived is sys.modules["derived"].Derived, isinstance(value, sys.modules["base"].Base))
copy = pickle.loads(pickle.dumps(value))
print(copy.label(), type(copy) is type(value), copy.size)
