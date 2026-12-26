import math
import struct

import finance


def bits(value):
    return struct.unpack("=Q", struct.pack("=d", value))[0]


nan = struct.unpack("=d", struct.pack("=Q", 0x7FF8000000000042))[0]
for value in [250.0, -0.0, float("inf"), nan]:
    tax = finance.calculate_tax(value)
    print("tax:0:nan" if math.isnan(tax) else f"tax:0:{bits(tax):016x}")
    print(f"identity:0:{bits(finance.identity(value)):016x}")

for value in [False, True]:
    print(f"bool:0:{int(finance.negate(value))}")


for function in [
    finance.integer_result,
    finance.huge_integer_result,
    finance.boolean_result,
]:
    value = function()
    print(f"conversion:4:the C ABI requires a float result; Python returned {type(value).__name__}")

# Native code words the message the same way on every release, so only the
# exception type comes from CPython.
try:
    finance.reciprocal(0.0)
except Exception as error:
    text = f"{type(error).__name__}: division by zero"

print(f"exception:1:{text}")
text = text.encode()
for capacity in range(20):
    prefix = text[: max(capacity - 1, 0)].decode("utf-8", errors="ignore")
    print(f"short:{capacity}:1:{len(text) + 1}:{prefix}")
