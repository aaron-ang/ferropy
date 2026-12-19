import os
import warnings

# The binary's modules live in its cache, so the warnings name each file by
# its name alone, as they do in the test's directory.
warnings.formatwarning = lambda message, category, filename, lineno, line=None: (
    f"{os.path.basename(filename)}:{lineno}: {category.__name__}: {message}\n"
)

import helper


def untyped(x):
    return x


print(helper.pattern(), untyped(1))
if os.environ.get("FAIL"):
    helper.fail(0)
