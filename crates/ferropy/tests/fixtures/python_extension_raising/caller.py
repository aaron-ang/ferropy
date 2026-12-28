import os
import sys
import traceback

import app

print(app.run(), "broken" in sys.modules)
for attempt in range(2):
    try:
        import broken
    except ZeroDivisionError as error:
        frames = [(os.path.basename(frame.filename), frame.name) for frame in traceback.extract_tb(error.__traceback__) if os.path.basename(frame.filename) == "broken.py"]
        print(attempt, type(error).__name__, frames, "broken" in sys.modules)
