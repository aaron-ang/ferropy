import traceback

import boxes

print(boxes.param(1), boxes.param(1)[0] is boxes.param.__type_params__[0])
print(boxes.uses(3), boxes.uses.__annotations__)
b = boxes.Box(1)
print(b.item, b.kind(), b.both(2), boxes.Box[int])
print(b.kind()[0] is boxes.Box.__type_params__[0])
try:
    b.fail(1)
except ZeroDivisionError as error:
    print([(f.name, f.lineno, f.colno) for f in traceback.extract_tb(error.__traceback__)])
