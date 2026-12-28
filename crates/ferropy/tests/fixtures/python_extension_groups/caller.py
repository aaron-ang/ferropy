import traceback

import groups

print(groups.split(ValueError(1)))
print(groups.split(ExceptionGroup("g", [ValueError(1), ValueError(2)])))
for exc in [TypeError(1), KeyError(2), ExceptionGroup("g", [ValueError(1), TypeError(2), KeyError(3)])]:
    try:
        groups.split(exc)
    except BaseException as error:
        print(repr(error), repr(error.__context__), repr(error.__cause__))
        print([(f.name, f.lineno, f.colno) for f in traceback.extract_tb(error.__traceback__)])
