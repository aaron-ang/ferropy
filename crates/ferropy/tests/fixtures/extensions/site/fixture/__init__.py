import os

# delvewheel's patch, which Windows needs to find the helper.
if os.name == "nt":
    os.add_dll_directory(
        os.path.abspath(os.path.join(os.path.dirname(__file__), os.pardir, "fixture.libs"))
    )

from fixture._native import add
