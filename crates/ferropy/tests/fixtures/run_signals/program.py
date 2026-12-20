import os
import signal
import sys

print(sys.executable, flush=True)
if len(sys.argv) > 1:
    os.kill(os.getpid(), signal.SIGTERM)
signal.pause()
