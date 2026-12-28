import importlib.resources
import os
import pkgutil
import subprocess
import sys
from pathlib import Path

import pkg

print(pkg.value(), importlib.resources.files("pkg.sub").joinpath("data.txt").read_text(), end="")
print(Path(pkg.__file__).parent.joinpath("data.txt").read_text(), end="")
print(importlib.resources.files("pkg").joinpath("data.txt").read_text(), end="")
print(pkgutil.get_data("pkg", "data.txt").decode(), end="")
print(pkgutil.get_data("pkg.sub", "data.txt").decode(), end="")
print(pkg.core.__loader__.name, os.path.basename(pkg.core.__loader__.get_filename("pkg.core")))
print(subprocess.run([sys.executable, "-m", "pkg.core"], capture_output=True, text=True).stdout, end="")
