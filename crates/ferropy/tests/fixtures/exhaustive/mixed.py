# The programs of this directory in one, except those for `math`. Its use of
# `sys.monitoring` needs the interpreter, so the programs' functions run as
# native code that works on the interpreter's objects.
import sys
from pathlib import Path
from types import CodeType

sources: set[str] = set()


# Called when a function's source starts, but not when its native code does.
def started(code: CodeType, offset: int) -> object:
    sources.add(f"{Path(code.co_filename).stem}.{code.co_qualname}")
    return sys.monitoring.DISABLE


if sys.version_info >= (3, 12):
    sys.monitoring.use_tool_id(sys.monitoring.PROFILER_ID, "sources")
    start = sys.monitoring.events.PY_START
    sys.monitoring.register_callback(sys.monitoring.PROFILER_ID, start, started)
    sys.monitoring.set_events(sys.monitoring.PROFILER_ID, start)

import bytes_methods
import endings
import exceptions
import floats
import integers
import number_lists
import sequences
import str_methods

# The test compares standard output with CPython's, where every function runs
# from source.
print(*sorted(sources), file=sys.stderr)
