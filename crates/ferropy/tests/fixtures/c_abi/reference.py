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

def show_optional(name, status, has, data):
    if all(0x20 <= byte < 0x7F for byte in data):
        text = data.decode()
    else:
        text = "hex:" + data.hex()
    print(f"{name}:{int(has)}:{status}:{text}")


INT64_MIN = -(2**63)
INT64_MAX = 2**63 - 1
for value in [INT64_MIN, -1, 0, 1, INT64_MAX]:
    print(f"optional_integer:0:1:{finance.optional_integer(value)}")
print("optional_integer_none:0:0:0")

nan_value = struct.unpack("=d", struct.pack("=Q", 0x7FF8000000000042))[0]
for value in [-0.0, nan_value, float("inf")]:
    print(f"optional_float:0:1:{bits(finance.optional_float(value)):016x}")
print("optional_float_none:0:0:0000000000000000")

for value in [False, True]:
    print(f"optional_bool:0:1:{int(finance.optional_bool(value))}")
print("optional_bool_none:0:0:0")

for text in ["", "", "a\x00b", multibyte]:
    show_optional("optional_text", 0, True, finance.optional_text(text).encode())
show_optional("optional_text_none", 0, False, b"")
show_optional("optional_text_absent_null", 0, False, b"")
show_optional("optional_text_absent_invalid", 0, False, b"")
print("optional_text_null:3:1:the argument `text` must not be null when its length is nonzero")
print("optional_text_invalid:3:1:the argument `text` is not valid UTF-8")
print("counted_null_flag:3:the has_result pointer must not be null")
print("counted_null_result:3:the result pointer must not be null")
print("counted_calls:0")
print("optional_short:5:1:10")
show("optional_take", 0, multibyte_bytes)

print("overflow_or_none:4:1:the C ABI requires an int result that fits in int64_t")
print("wrong_kind_or_none:4:1:the C ABI requires an int result; Python returned bool")
print("wrong_kind_none:0:0:0")
print("failing_or_none:1:1:ZeroDivisionError: division by zero")

print(f"flags_before:0:{finance.flags_before(5, 7)}")
print(f"flags_before_none:0:{finance.flags_before(5, None)}")
print(f"flags_after:0:{finance.flags_after(7, 5)}")
print(f"flags_after_none:0:{finance.flags_after(None, 5)}")
print(f"keep_flag:0:1:{finance.keep_flag(1, 9)}")
print("keep_flag_none:0:0:0")
print(f"plain_flag:0:{finance.plain_flag(4)}")
print(f"optional_double:0:1:{bits(finance.optional_double(2.5)):016x}")
print("optional_double_none:0:0:0000000000000000")
print(f"optional_restrict:0:1:{finance.optional_restrict(6)}")

show("mixed", 0, finance.mixed(True, 7, 2.5, "ab", 9).encode())
show("mixed_absent", 0, finance.mixed(None, 7, None, None, 9).encode())

for name in ["pipe", "reversed", "optional", "union", "attribute"]:
    function = getattr(finance, f"spelled_{name}")
    print(f"spelled_{name}:0:{function(3)}")
    print(f"spelled_{name}_none:0:{function(None)}")
for name in ["pipe", "reversed", "optional", "union", "attribute"]:
    function = getattr(finance, f"result_{name}")
    show_optional(f"result_{name}", 0, True, function(True).encode())
    show_optional(f"result_{name}", 0, False, b"")

print(f"defaulted_bool_omitted:0:{int(finance.defaulted_bool())}")
print(f"defaulted_bool_given:0:{int(finance.defaulted_bool(False))}")
print(f"defaulted_float_omitted:0:{bits(finance.defaulted_float()):016x}")
print(f"defaulted_float_given:0:{bits(finance.defaulted_float(2.5)):016x}")
print(f"defaulted_integer_omitted:0:{finance.defaulted_integer()}")
print(f"defaulted_integer_given:0:{finance.defaulted_integer(3)}")
show("defaulted_text_omitted", 0, finance.defaulted_text().encode())
show("defaulted_text_omitted", 0, finance.defaulted_text().encode())
show("defaulted_text_given", 0, finance.defaulted_text("given").encode())
print("defaulted_text_null:3:the argument `text` must not be null when its length is nonzero")
print("defaulted_text_invalid:3:the argument `text` is not valid UTF-8")
print(f"optional_default_integer_omitted:0:{finance.optional_default_integer()}")
print(f"optional_default_integer_none:0:{finance.optional_default_integer(None)}")
print(f"optional_default_integer_value:0:{finance.optional_default_integer(5)}")
print(f"optional_default_float_omitted:0:{bits(finance.optional_default_float()):016x}")
print(f"optional_default_float_none:0:{bits(finance.optional_default_float(None)):016x}")
print(f"optional_default_float_value:0:{bits(finance.optional_default_float(2.0)):016x}")
show("optional_default_bool_omitted", 0, finance.optional_default_bool().encode())
show("optional_default_bool_none", 0, finance.optional_default_bool(None).encode())
show("optional_default_bool_value", 0, finance.optional_default_bool(False).encode())
show("optional_default_text_omitted", 0, finance.optional_default_text().encode())
show("optional_default_text_none", 0, finance.optional_default_text(None).encode())
show("optional_default_text_value", 0, finance.optional_default_text("xy").encode())
print(f"optional_none_default_value:0:{finance.optional_none_default(4)}")
print(f"optional_none_default_none:0:{finance.optional_none_default(None)}")
show("expression_none_default_omitted", 0, finance.expression_none_default().encode())
show("expression_none_default_none", 0, finance.expression_none_default(None).encode())
show("expression_none_default_value", 0, finance.expression_none_default(4).encode())
show("float_default_omitted", 0, finance.float_default().encode())
show("float_default_given", 0, finance.float_default(2.5).encode())
show("integer_default_omitted", 0, finance.integer_default().encode())
show("integer_default_given", 0, finance.integer_default(5).encode())
show("big_default_omitted", 0, finance.big_default().encode())
show("big_default_given", 0, finance.big_default(5).encode())
print(f"counted_default_first:0:{finance.counted_default()}")
print(f"counted_default_second:0:{finance.counted_default()}")
print(f"id_counter:0:{finance.id_counter()}")
print(f"rebound_default_omitted:0:{finance.rebound_default()}")
print(f"rebound_default_given:0:{finance.rebound_default(5)}")
show("mixed_defaults_all", 0, finance.mixed_defaults(1, 20, 30, kwonly=40, last=50).encode())
show("mixed_defaults_omitted", 0, finance.mixed_defaults(1, last=50).encode())
show("names_default_omitted", 0, finance.names_default().encode())
show("names_default_given", 0, finance.names_default(10, 20, 30).encode())
show("tagged_omitted", 0, finance.tagged("x").encode())
print("tagged_invalid:3:the argument `text` is not valid UTF-8")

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
