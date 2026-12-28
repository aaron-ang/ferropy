import importlib
import importlib.machinery
import importlib.resources
import os
import pickle
import pkgutil
import subprocess
import sys
from pathlib import Path

import pkg.core
import pkg.plugin

print(pkg.run(1), pkg.Item(3).double(), pkg.plugin.size(), pkg.data(), end="")
print(importlib.resources.files("pkg").joinpath("data.txt").read_text(), end="")
print(pkgutil.get_data("pkg", "data.txt"))
here = Path(__file__).resolve().parent
for module in (pkg, pkg.core, pkg.sub, pkg.sub.mod, pkg.ns.deep, sys.modules["helpers"]):
    print(module.__name__, module.__package__, Path(module.__file__).resolve().parent.relative_to(here))
for package in (pkg, pkg.sub, pkg.ns):
    print([os.path.relpath(path, here) for path in package.__path__])
print(importlib.resources.files("pkg.ns").joinpath("deep.py").is_file())
later = here / "later"
(later / "ns").mkdir(parents=True, exist_ok=True)
(later / "ns" / "extra.py").write_text("EXTRA = 1\n")
pkg.__path__.append(str(later))
print(importlib.import_module("pkg.ns.extra").EXTRA)
print(pickle.loads(pickle.dumps(pkg.Item(5))).size)
print(importlib.reload(pkg) is pkg, pkg.__package__, pkg.__spec__.parent, pkg.run(1))
print(importlib.reload(pkg.core).__name__, Path(pkg.__file__).parent.name)
kept = pkg.__path__
for path in ([str(later)], []):
    pkg.__path__ = path
    sys.modules.pop("pkg.core", None)
    try:
        importlib.import_module("pkg.core")
    except ModuleNotFoundError as error:
        print(error.name)
pkg.__path__ = kept
print(importlib.import_module("pkg.core").__name__)
print(subprocess.run([sys.executable, "-m", "pkg"], capture_output=True, text=True).stdout, end="")
if "FERROPY_EXTENSION" in os.environ:
    assert pkg.__file__ == pkg.__spec__.origin
    assert Path(pkg.__file__).name == "__init__" + importlib.machinery.EXTENSION_SUFFIXES[0]
    assert type(pkg.__spec__.loader) is importlib.machinery.ExtensionFileLoader
