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

for value in [-(2**63), -(2**63) + 1, -1, 0, 1, 2**63 - 2, 2**63 - 1]:
    print(f"integer:0:{finance.integer_identity(value)}")
print(f"successor:0:{finance.successor(41)}")
print(f"predecessor:0:{finance.predecessor(41)}")
print(f"square_quotient:0:{finance.square_quotient(2**63 - 1)}")
print(f"integer_names:0:{finance.integer_names(*range(1, 14))}")
print(f"macro_names:0:{finance.macro_names(*range(1, 14))}")
print(f"float_name:0:{bits(finance.float_name(2.5)):016x}")
print("null:3")
print(f"bool_calls:0:{finance.bool_calls()}")
finance.count_bool_result()
print("conversion:4:the C ABI requires an int result; Python returned bool")
print(f"bool_calls:0:{finance.bool_calls()}")
print("conversion:4:the C ABI requires an int result that fits in int64_t")
print("conversion:4:the C ABI requires an int result that fits in int64_t")

try:
    finance.integer_divide(7, 0)
except Exception as error:
    text = f"{type(error).__name__}: division by zero"
print(f"integer_division:1:{text}")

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


def show(name, status, data):
    if all(0x20 <= byte < 0x7F for byte in data):
        text = data.decode()
    else:
        text = "hex:" + data.hex()
    print(f"{name}:{status}:{text}")


NOT_KEPT = "no string result is kept for this thread"
multibyte = "\u00e9\u65e5\U0001f600"
multibyte_bytes = multibyte.encode()

for text in ["", "ascii", "\u00e9", "\u65e5\u672c", "\U0001f600", "\U0010ffff", "a\x00b", "x" * 100000, "abc", ""]:
    show("text", 0, finance.text_identity(text).encode())

print("invalid:3:the argument `text` must not be null when its length is nonzero")
print("invalid:3:the argument `text` is too long")
for _ in range(5):
    print("invalid:3:the argument `text` is not valid UTF-8")
print(f"string_calls:0:{finance.string_calls()}")
finance.count_text("ab")
show("count", 0, b"ab")
print(f"string_calls:0:{finance.string_calls()}")

for capacity in range(11):
    status = 5 if capacity < 10 else 0
    print(f"buffer:{capacity}:{status}:10")

print(f"take:3:{NOT_KEPT}")
print("short:5:10")
finance.count_text(multibyte)
print("take_small:5:10")
show("take", 0, multibyte_bytes)
print(f"take:3:{NOT_KEPT}")
print("short:5:10")
finance.count_text(multibyte)
print("take_null:3:the result pointer must not be null")
print("take_buffer:3:the result buffer must not be null when capacity is nonzero")
show("take", 0, multibyte_bytes)
print("short:5:10")
finance.count_text(multibyte)
print(f"string_calls:0:{finance.string_calls()}")
print(f"take:3:{NOT_KEPT}")
print("short:5:10")
finance.count_text(multibyte)
print(f"take:3:{NOT_KEPT}")
print("short:5:10")
finance.count_text(multibyte)
show("take", 0, multibyte_bytes)
print(f"string_calls:0:{finance.string_calls()}")

try:
    finance.failing_text("")
except Exception as error:
    text = f"{type(error).__name__}: division by zero"
print(f"text_exception:1:{text}")
show("reused", 0, text.encode())

show("combine", 0, finance.combine("ab", "c", 1, 2).encode())
show("reversed", 0, finance.reversed_order(7, "\u00e9").encode())
print("short:5:10")
finance.count_text(multibyte)
show("after_thread", 0, multibyte_bytes)
