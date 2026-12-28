#include <assert.h>
#include <errno.h>
#include <inttypes.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <windows.h>
#else
#include <pthread.h>
#endif

/* Last, so that the macros of the system headers cannot break it. */
#include "finance.h"

static void number(const char *name, uint32_t status, double value) {
    uint64_t bits;
    memcpy(&bits, &value, sizeof(bits));
    printf("%s:%u:%016" PRIx64 "\n", name, (unsigned)status, bits);
}

static void scalar_results(void) {
    uint64_t nan_bits = UINT64_C(0x7ff8000000000042);
    double nan;
    memcpy(&nan, &nan_bits, sizeof(nan));
    double values[] = {250.0, -0.0, INFINITY, nan};
    for (size_t index = 0; index < sizeof(values) / sizeof(values[0]); index++) {
        double value = 123.5;
        uint32_t status = ferropy_finance_calculate_tax(values[index], &value, NULL);
        if (isnan(value)) {
            printf("tax:%u:nan\n", (unsigned)status);
        } else {
            number("tax", status, value);
        }
        status = ferropy_finance_identity(values[index], &value, NULL);
        number("identity", status, value);
    }
    for (unsigned index = 0; index < 2; index++) {
        bool value = false;
        uint32_t status = ferropy_finance_negate(index != 0, &value, NULL);
        printf("bool:%u:%u\n", (unsigned)status, (unsigned)value);
    }
}

static void exceptions(void) {
    char buffer[128];
    Ferropy_finance_Error error;
    error.buffer = buffer;
    error.capacity = sizeof(buffer);
    double value = 123.5;
    uint32_t status = ferropy_finance_reciprocal(0.0, &value, &error);
    assert(value == 123.5);
    assert(error.required == strlen(buffer) + 1);
    printf("exception:%u:%s\n", (unsigned)status, buffer);

    for (size_t capacity = 0; capacity < 20; capacity++) {
        memset(buffer, '!', sizeof(buffer));
        error.buffer = capacity == 0 ? NULL : buffer;
        error.capacity = capacity;
        status = ferropy_finance_reciprocal(0.0, &value, &error);
        assert(value == 123.5);
        assert(buffer[capacity] == '!');
        printf("short:%zu:%u:%zu:%s\n", capacity, (unsigned)status, error.required,
               capacity == 0 ? "" : buffer);
    }
}

static void integer_status(const char *name, uint32_t status, int64_t value) {
    printf("%s:%u:%" PRId64 "\n", name, (unsigned)status, value);
}

static void integer_results(void) {
    int64_t values[] = {INT64_MIN, INT64_MIN + 1, -1, 0, 1, INT64_MAX - 1, INT64_MAX};
    for (size_t index = 0; index < sizeof(values) / sizeof(values[0]); index++) {
        int64_t value = 123;
        uint32_t status = ferropy_finance_integer_identity(values[index], &value, NULL);
        integer_status("integer", status, value);
    }
    int64_t value = 123;
    uint32_t status = ferropy_finance_successor(41, &value, NULL);
    integer_status("successor", status, value);
    status = ferropy_finance_predecessor(41, &value, NULL);
    integer_status("predecessor", status, value);
    status = ferropy_finance_square_quotient(INT64_MAX, &value, NULL);
    integer_status("square_quotient", status, value);

    status = ferropy_finance_integer_names(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13,
                                           &value, NULL);
    integer_status("integer_names", status, value);
    status = ferropy_finance_macro_names(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13,
                                         &value, NULL);
    integer_status("macro_names", status, value);
    double named = 0.0;
    status = ferropy_finance_float_name(2.5, &named, NULL);
    number("float_name", status, named);

    status = ferropy_finance_count_bool_result(NULL, NULL);
    printf("null:%u\n", (unsigned)status);
    status = ferropy_finance_bool_calls(&value, NULL);
    integer_status("bool_calls", status, value);
}

static void integer_conversions(void) {
    char buffer[128];
    Ferropy_finance_Error error = {buffer, sizeof(buffer), 0};
    int64_t value = 123;
    uint32_t status = ferropy_finance_count_bool_result(&value, &error);
    assert(value == 123);
    assert(error.required == strlen(buffer) + 1);
    printf("conversion:%u:%s\n", (unsigned)status, buffer);
    status = ferropy_finance_bool_calls(&value, NULL);
    integer_status("bool_calls", status, value);

    value = 123;
    status = ferropy_finance_successor(INT64_MAX, &value, &error);
    assert(value == 123);
    assert(error.required == strlen(buffer) + 1);
    printf("conversion:%u:%s\n", (unsigned)status, buffer);

    value = 123;
    status = ferropy_finance_predecessor(INT64_MIN, &value, &error);
    assert(value == 123);
    assert(error.required == strlen(buffer) + 1);
    printf("conversion:%u:%s\n", (unsigned)status, buffer);

    value = 123;
    status = ferropy_finance_integer_divide(7, 0, &value, &error);
    assert(value == 123);
    assert(error.required == strlen(buffer) + 1);
    printf("integer_division:%u:%s\n", (unsigned)status, buffer);
}

static const char multibyte[] = "\xc3\xa9\xe6\x97\xa5\xf0\x9f\x98\x80";
static const size_t multibyte_length = sizeof(multibyte) - 1;

static void show_bytes(const char *name, uint32_t status, const unsigned char *bytes,
                       size_t length) {
    bool printable = true;
    for (size_t index = 0; index < length; index++) {
        if (bytes[index] < 0x20 || bytes[index] >= 0x7f) {
            printable = false;
        }
    }
    printf("%s:%u:", name, (unsigned)status);
    if (printable) {
        fwrite(bytes, 1, length, stdout);
    } else {
        printf("hex:");
        for (size_t index = 0; index < length; index++) {
            printf("%02x", bytes[index]);
        }
    }
    printf("\n");
}

static void text_round_trip(const char *text, size_t length) {
    char *buffer = malloc(length + 1);
    assert(buffer != NULL);
    Ferropy_finance_String result = {buffer, length + 1, 0};
    uint32_t status = ferropy_finance_text_identity(text, length, &result, NULL);
    assert(result.required == length + 1);
    show_bytes("text", status, (const unsigned char *)buffer, result.required - 1);
    free(buffer);
}

static void invalid_text(const char *label, const char *text, size_t length) {
    char buffer[64];
    memset(buffer, '!', sizeof(buffer));
    Ferropy_finance_String result = {buffer, sizeof(buffer), 77};
    char message[160];
    Ferropy_finance_Error error = {message, sizeof(message), 0};
    uint32_t status = ferropy_finance_count_text(text, length, &result, &error);
    assert(result.required == 77);
    for (size_t index = 0; index < sizeof(buffer); index++) {
        assert(buffer[index] == '!');
    }
    printf("%s:%u:%s\n", label, (unsigned)status, message);
}

static void round_trips(void) {
    static const char raw[3] = {'a', 'b', 'c'};
    static const char embedded[3] = {'a', '\0', 'b'};
    text_round_trip("", 0);
    text_round_trip("ascii", 5);
    text_round_trip("\xc3\xa9", 2);
    text_round_trip("\xe6\x97\xa5\xe6\x9c\xac", 6);
    text_round_trip("\xf0\x9f\x98\x80", 4);
    text_round_trip("\xf4\x8f\xbf\xbf", 4);
    text_round_trip(embedded, 3);
    static char long_text[100000];
    memset(long_text, 'x', sizeof(long_text));
    text_round_trip(long_text, sizeof(long_text));
    text_round_trip(raw, 3);

    char buffer[1];
    Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
    uint32_t status = ferropy_finance_text_identity(NULL, 0, &result, NULL);
    show_bytes("text", status, (const unsigned char *)buffer, result.required - 1);
}

static void invalid_arguments(void) {
    static const char lone[] = "\x80";
    static const char truncated[] = "\xe6\x97";
    static const char overlong[] = "\xc0\x80";
    static const char surrogate[] = "\xed\xa0\x80";
    static const char above[] = "\xf4\x90\x80\x80";
    invalid_text("invalid", NULL, 3);
    invalid_text("invalid", "", SIZE_MAX);
    invalid_text("invalid", lone, sizeof(lone) - 1);
    invalid_text("invalid", truncated, sizeof(truncated) - 1);
    invalid_text("invalid", overlong, sizeof(overlong) - 1);
    invalid_text("invalid", surrogate, sizeof(surrogate) - 1);
    invalid_text("invalid", above, sizeof(above) - 1);
    int64_t calls = -1;
    uint32_t status = ferropy_finance_string_calls(&calls, NULL);
    integer_status("string_calls", status, calls);
    char buffer[32];
    Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
    status = ferropy_finance_count_text("ab", 2, &result, NULL);
    show_bytes("count", status, (const unsigned char *)buffer, result.required - 1);
    status = ferropy_finance_string_calls(&calls, NULL);
    integer_status("string_calls", status, calls);
}

static void capacities(void) {
    for (size_t capacity = 0; capacity <= multibyte_length + 1; capacity++) {
        char buffer[32];
        memset(buffer, '!', sizeof(buffer));
        Ferropy_finance_String result = {capacity == 0 ? NULL : buffer, capacity, 0};
        uint32_t status = ferropy_finance_text_identity(multibyte, multibyte_length, &result,
                                                       NULL);
        assert(result.required == multibyte_length + 1);
        if (capacity < multibyte_length + 1) {
            assert(status == FERROPY_FINANCE_BUFFER_TOO_SMALL);
            for (size_t index = 0; index < sizeof(buffer); index++) {
                assert(buffer[index] == '!');
            }
        } else {
            assert(status == FERROPY_FINANCE_OK);
            assert(memcmp(buffer, multibyte, multibyte_length) == 0);
            assert(buffer[multibyte_length] == 0);
            for (size_t index = multibyte_length + 1; index < sizeof(buffer); index++) {
                assert(buffer[index] == '!');
            }
        }
        printf("buffer:%zu:%u:%zu\n", capacity, (unsigned)status, result.required);
    }
}

static void take_empty(void) {
    char buffer[32];
    char message[160];
    Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
    Ferropy_finance_Error error = {message, sizeof(message), 0};
    uint32_t status = ferropy_finance_take_string(&result, &error);
    assert(result.required == 0);
    printf("take:%u:%s\n", (unsigned)status, message);
}

static void take_big(void) {
    char buffer[32];
    Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
    uint32_t status = ferropy_finance_take_string(&result, NULL);
    show_bytes("take", status, (const unsigned char *)buffer, result.required - 1);
}

static void short_count(size_t capacity) {
    char buffer[32];
    memset(buffer, '!', sizeof(buffer));
    Ferropy_finance_String result = {buffer, capacity, 0};
    uint32_t status = ferropy_finance_count_text(multibyte, multibyte_length, &result, NULL);
    printf("short:%u:%zu\n", (unsigned)status, result.required);
}

static void takes(void) {
    char buffer[32];
    memset(buffer, '!', sizeof(buffer));
    char message[160];
    Ferropy_finance_Error error = {message, sizeof(message), 0};
    take_empty();
    short_count(4);
    Ferropy_finance_String partial = {buffer, 4, 0};
    uint32_t status = ferropy_finance_take_string(&partial, &error);
    for (size_t index = 0; index < sizeof(buffer); index++) {
        assert(buffer[index] == '!');
    }
    printf("take_small:%u:%zu\n", (unsigned)status, partial.required);
    take_big();
    take_empty();

    short_count(1);
    status = ferropy_finance_take_string(NULL, &error);
    printf("take_null:%u:%s\n", (unsigned)status, message);
    Ferropy_finance_String no_buffer = {NULL, 5, 0};
    status = ferropy_finance_take_string(&no_buffer, &error);
    printf("take_buffer:%u:%s\n", (unsigned)status, message);
    take_big();

    short_count(1);
    int64_t calls = -1;
    status = ferropy_finance_string_calls(&calls, NULL);
    integer_status("string_calls", status, calls);
    take_empty();

    short_count(1);
    status = ferropy_finance_identity(1.0, NULL, NULL);
    assert(status == FERROPY_FINANCE_INVALID_ARGUMENT);
    take_empty();

    short_count(1);
    take_big();
    status = ferropy_finance_string_calls(&calls, NULL);
    integer_status("string_calls", status, calls);
}

static void text_exception(void) {
    char buffer[16];
    memset(buffer, '!', sizeof(buffer));
    Ferropy_finance_String result = {buffer, sizeof(buffer), 77};
    char message[128];
    Ferropy_finance_Error error = {message, sizeof(message), 0};
    uint32_t status = ferropy_finance_failing_text("", 0, &result, &error);
    assert(result.required == 77);
    for (size_t index = 0; index < sizeof(buffer); index++) {
        assert(buffer[index] == '!');
    }
    printf("text_exception:%u:%s\n", (unsigned)status, message);
}

static void argument_in_error_buffer(void) {
    char buffer[64];
    Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
    char message[128];
    Ferropy_finance_Error error = {message, sizeof(message), 0};
    uint32_t status = ferropy_finance_failing_text("", 0, &result, &error);
    assert(status == FERROPY_FINANCE_EXCEPTION);
    status = ferropy_finance_text_identity(message, error.required - 1, &result, &error);
    assert(error.required == 0);
    assert(message[0] == 0);
    show_bytes("reused", status, (const unsigned char *)buffer, result.required - 1);
}

static void names(void) {
    char buffer[64];
    Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
    uint32_t status = ferropy_finance_combine("ab", 2, "c", 1, 1, 2, &result, NULL);
    show_bytes("combine", status, (const unsigned char *)buffer, result.required - 1);
    status = ferropy_finance_reversed_order(7, "\xc3\xa9", 2, &result, NULL);
    show_bytes("reversed", status, (const unsigned char *)buffer, result.required - 1);
}

static void show_optional(const char *name, uint32_t status, bool has, const unsigned char *bytes,
                          size_t length) {
    char label[64];
    snprintf(label, sizeof(label), "%s:%d", name, (int)has);
    show_bytes(label, status, bytes, length);
}

static void optional_integer_line(const char *label, uint32_t status, bool has, int64_t value) {
    printf("%s:%u:%d:%" PRId64 "\n", label, (unsigned)status, (int)has, has ? value : 0);
}

static void optional_float_line(const char *label, uint32_t status, bool has, double value) {
    uint64_t bits = 0;
    if (has) {
        memcpy(&bits, &value, sizeof(bits));
    }
    printf("%s:%u:%d:%016" PRIx64 "\n", label, (unsigned)status, (int)has, bits);
}

static void optional_integers(void) {
    int64_t values[] = {INT64_MIN, -1, 0, 1, INT64_MAX};
    for (size_t index = 0; index < sizeof(values) / sizeof(values[0]); index++) {
        bool has = false;
        int64_t value = 123;
        uint32_t status = ferropy_finance_optional_integer(true, values[index], &has, &value, NULL);
        optional_integer_line("optional_integer", status, has, value);
    }
    bool has = true;
    int64_t value = 123;
    uint32_t status = ferropy_finance_optional_integer(false, 4242, &has, &value, NULL);
    assert(!has && value == 123);
    optional_integer_line("optional_integer_none", status, has, value);
}

static void optional_floats(void) {
    uint64_t nan_bits = UINT64_C(0x7ff8000000000042);
    double nan;
    memcpy(&nan, &nan_bits, sizeof(nan));
    double values[] = {-0.0, nan, INFINITY};
    for (size_t index = 0; index < sizeof(values) / sizeof(values[0]); index++) {
        bool has = false;
        double value = 123.5;
        uint32_t status = ferropy_finance_optional_float(true, values[index], &has, &value, NULL);
        optional_float_line("optional_float", status, has, value);
    }
    bool has = true;
    double value = 123.5;
    uint32_t status = ferropy_finance_optional_float(false, 9.0, &has, &value, NULL);
    assert(!has && value == 123.5);
    optional_float_line("optional_float_none", status, has, value);
}

static void optional_bools(void) {
    bool values[] = {false, true};
    for (size_t index = 0; index < sizeof(values) / sizeof(values[0]); index++) {
        bool has = false;
        bool value = false;
        uint32_t status = ferropy_finance_optional_bool(true, values[index], &has, &value, NULL);
        printf("optional_bool:%u:%d:%d\n", (unsigned)status, (int)has, has ? (int)value : 0);
    }
    bool has = true;
    bool value = true;
    uint32_t status = ferropy_finance_optional_bool(false, true, &has, &value, NULL);
    assert(!has && value);
    printf("optional_bool_none:%u:%d:%d\n", (unsigned)status, (int)has, has ? (int)value : 0);
}

static void optional_texts(void) {
    static const char embedded[3] = {'a', '\0', 'b'};
    static const char invalid[] = "\x80";
    struct {
        const char *text;
        size_t length;
    } cases[] = {{"", 0}, {NULL, 0}, {embedded, 3}, {multibyte, multibyte_length}};
    for (size_t index = 0; index < sizeof(cases) / sizeof(cases[0]); index++) {
        char buffer[64];
        memset(buffer, '!', sizeof(buffer));
        bool has = false;
        Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
        uint32_t status = ferropy_finance_optional_text(true, cases[index].text, cases[index].length,
                                                        &has, &result, NULL);
        show_optional("optional_text", status, has, (const unsigned char *)buffer,
                      result.required - 1);
    }

    char buffer[64];
    memset(buffer, '!', sizeof(buffer));
    bool has = true;
    Ferropy_finance_String result = {buffer, sizeof(buffer), 77};
    uint32_t status = ferropy_finance_optional_text(false, NULL, 0, &has, &result, NULL);
    assert(!has && result.required == 77 && buffer[0] == '!' && buffer[sizeof(buffer) - 1] == '!');
    show_optional("optional_text_none", status, has, (const unsigned char *)buffer, 0);

    has = true;
    status = ferropy_finance_optional_text(false, NULL, 5, &has, &result, NULL);
    assert(!has && result.required == 77);
    show_optional("optional_text_absent_null", status, has, (const unsigned char *)buffer, 0);
    has = true;
    status = ferropy_finance_optional_text(false, invalid, 1, &has, &result, NULL);
    assert(!has && result.required == 77);
    show_optional("optional_text_absent_invalid", status, has, (const unsigned char *)buffer, 0);

    char message[160];
    Ferropy_finance_Error error = {message, sizeof(message), 0};
    has = true;
    status = ferropy_finance_optional_text(true, NULL, 5, &has, &result, &error);
    assert(has && result.required == 77);
    printf("optional_text_null:%u:%d:%s\n", (unsigned)status, (int)has, message);
    status = ferropy_finance_optional_text(true, invalid, 1, &has, &result, &error);
    assert(has && result.required == 77);
    printf("optional_text_invalid:%u:%d:%s\n", (unsigned)status, (int)has, message);

    int64_t before = 0;
    int64_t after = 0;
    assert(ferropy_finance_string_calls(&before, NULL) == FERROPY_FINANCE_OK);
    status = ferropy_finance_counted_optional_text(true, "a", 1, NULL, &result, &error);
    printf("counted_null_flag:%u:%s\n", (unsigned)status, message);
    status = ferropy_finance_counted_optional_text(true, "a", 1, &has, NULL, &error);
    printf("counted_null_result:%u:%s\n", (unsigned)status, message);
    assert(ferropy_finance_string_calls(&after, NULL) == FERROPY_FINANCE_OK);
    printf("counted_calls:%" PRId64 "\n", after - before);
}

static void optional_short_text(void) {
    char buffer[2];
    memset(buffer, '!', sizeof(buffer));
    bool has = false;
    Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
    uint32_t status = ferropy_finance_optional_text(true, multibyte, multibyte_length, &has,
                                                    &result, NULL);
    assert(buffer[0] == '!' && buffer[1] == '!');
    printf("optional_short:%u:%d:%u\n", (unsigned)status, (int)has, (unsigned)result.required);
    char taken[16];
    Ferropy_finance_String take = {taken, sizeof(taken), 0};
    status = ferropy_finance_take_string(&take, NULL);
    show_bytes("optional_take", status, (const unsigned char *)taken, take.required - 1);
}

static void optional_failures(void) {
    bool has = true;
    int64_t value = 123;
    char message[160];
    Ferropy_finance_Error error = {message, sizeof(message), 0};
    uint32_t status = ferropy_finance_overflow_or_none(true, &has, &value, &error);
    assert(has && value == 123);
    printf("overflow_or_none:%u:%d:%s\n", (unsigned)status, (int)has, message);

    has = true;
    status = ferropy_finance_wrong_kind_or_none(true, &has, &value, &error);
    assert(has && value == 123);
    printf("wrong_kind_or_none:%u:%d:%s\n", (unsigned)status, (int)has, message);

    has = true;
    status = ferropy_finance_wrong_kind_or_none(false, &has, &value, &error);
    assert(!has && value == 123);
    optional_integer_line("wrong_kind_none", status, has, value);

    has = true;
    status = ferropy_finance_failing_or_none(true, &has, &value, &error);
    assert(has && value == 123);
    printf("failing_or_none:%u:%d:%s\n", (unsigned)status, (int)has, message);
}

static void optional_names(void) {
    int64_t result = 0;
    uint32_t status = ferropy_finance_flags_before(5, true, 7, &result, NULL);
    printf("flags_before:%u:%" PRId64 "\n", (unsigned)status, result);
    status = ferropy_finance_flags_before(5, false, 7, &result, NULL);
    printf("flags_before_none:%u:%" PRId64 "\n", (unsigned)status, result);
    status = ferropy_finance_flags_after(true, 7, 5, &result, NULL);
    printf("flags_after:%u:%" PRId64 "\n", (unsigned)status, result);
    status = ferropy_finance_flags_after(false, 7, 5, &result, NULL);
    printf("flags_after_none:%u:%" PRId64 "\n", (unsigned)status, result);

    bool has = false;
    int64_t value = 0;
    status = ferropy_finance_keep_flag(1, true, 9, &has, &value, NULL);
    optional_integer_line("keep_flag", status, has, value);
    has = true;
    value = 123;
    status = ferropy_finance_keep_flag(0, true, 9, &has, &value, NULL);
    assert(!has && value == 123);
    optional_integer_line("keep_flag_none", status, has, value);
    status = ferropy_finance_plain_flag(4, &result, NULL);
    printf("plain_flag:%u:%" PRId64 "\n", (unsigned)status, result);

    has = false;
    double number = 0.0;
    status = ferropy_finance_optional_double(true, 2.5, &has, &number, NULL);
    optional_float_line("optional_double", status, has, number);
    has = true;
    number = 123.5;
    status = ferropy_finance_optional_double(false, 9.0, &has, &number, NULL);
    assert(!has && number == 123.5);
    optional_float_line("optional_double_none", status, has, number);

    has = false;
    status = ferropy_finance_optional_restrict(true, 6, &has, &value, NULL);
    optional_integer_line("optional_restrict", status, has, value);
}

static void optional_mixed(void) {
    char buffer[64];
    Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
    uint32_t status = ferropy_finance_mixed(true, true, 7, true, 2.5, true, "ab", 2, 9,
                                            &result, NULL);
    show_bytes("mixed", status, (const unsigned char *)buffer, result.required - 1);
    status = ferropy_finance_mixed(false, true, 7, false, 9.9, false, NULL, 5, 9, &result, NULL);
    show_bytes("mixed_absent", status, (const unsigned char *)buffer, result.required - 1);
}

typedef uint32_t (*OptionalArgument)(bool, int64_t, int64_t *, Ferropy_finance_Error *);
typedef uint32_t (*OptionalText)(bool, bool *, Ferropy_finance_String *, Ferropy_finance_Error *);

static void optional_spellings(void) {
    OptionalArgument arguments[] = {
        ferropy_finance_spelled_pipe,
        ferropy_finance_spelled_reversed,
        ferropy_finance_spelled_optional,
        ferropy_finance_spelled_union,
        ferropy_finance_spelled_attribute,
    };
    const char *argument_names[] = {"spelled_pipe", "spelled_reversed", "spelled_optional",
                                    "spelled_union", "spelled_attribute"};
    for (size_t index = 0; index < sizeof(arguments) / sizeof(arguments[0]); index++) {
        int64_t value = 0;
        uint32_t status = arguments[index](true, 3, &value, NULL);
        printf("%s:%u:%" PRId64 "\n", argument_names[index], (unsigned)status, value);
        status = arguments[index](false, 0, &value, NULL);
        printf("%s_none:%u:%" PRId64 "\n", argument_names[index], (unsigned)status, value);
    }

    OptionalText results[] = {
        ferropy_finance_result_pipe,
        ferropy_finance_result_reversed,
        ferropy_finance_result_optional,
        ferropy_finance_result_union,
        ferropy_finance_result_attribute,
    };
    const char *result_names[] = {"result_pipe", "result_reversed", "result_optional",
                                  "result_union", "result_attribute"};
    for (size_t index = 0; index < sizeof(results) / sizeof(results[0]); index++) {
        char buffer[32];
        bool has = false;
        Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
        uint32_t status = results[index](true, &has, &result, NULL);
        show_optional(result_names[index], status, has, (const unsigned char *)buffer,
                      has ? result.required - 1 : 0);
        has = false;
        result.required = 0;
        status = results[index](false, &has, &result, NULL);
        assert(!has && result.required == 0);
        show_optional(result_names[index], status, has, (const unsigned char *)buffer, 0);
    }
}

static void optionals(void) {
    optional_integers();
    optional_floats();
    optional_bools();
    optional_texts();
    optional_short_text();
    optional_failures();
    optional_names();
    optional_mixed();
    optional_spellings();
}

static void status_line(const char *label, uint32_t status, const char *message) {
    printf("%s:%u:%s\n", label, (unsigned)status, message);
}

static void float_bits_line(const char *label, uint32_t status, double value) {
    uint64_t bits = 0;
    memcpy(&bits, &value, sizeof(bits));
    printf("%s:%u:%016" PRIx64 "\n", label, (unsigned)status, bits);
}

static void defaults(void) {
    bool bool_value = false;
    uint32_t status = ferropy_finance_defaulted_bool(false, false, &bool_value, NULL);
    printf("defaulted_bool_omitted:%u:%d\n", (unsigned)status, (int)bool_value);
    status = ferropy_finance_defaulted_bool(true, false, &bool_value, NULL);
    printf("defaulted_bool_given:%u:%d\n", (unsigned)status, (int)bool_value);

    double float_value = 0.0;
    status = ferropy_finance_defaulted_float(false, INFINITY, &float_value, NULL);
    float_bits_line("defaulted_float_omitted", status, float_value);
    status = ferropy_finance_defaulted_float(true, 2.5, &float_value, NULL);
    float_bits_line("defaulted_float_given", status, float_value);

    int64_t integer_value = 0;
    status = ferropy_finance_defaulted_integer(false, INT64_MIN, &integer_value, NULL);
    integer_status("defaulted_integer_omitted", status, integer_value);
    status = ferropy_finance_defaulted_integer(true, 3, &integer_value, NULL);
    integer_status("defaulted_integer_given", status, integer_value);

    char buffer[64];
    Ferropy_finance_String text = {buffer, sizeof(buffer), 0};
    char message[160];
    Ferropy_finance_Error error = {message, sizeof(message), 0};
    status = ferropy_finance_defaulted_text(false, NULL, 3, &text, &error);
    show_bytes("defaulted_text_omitted", status, (const unsigned char *)buffer, text.required - 1);
    static const char invalid[] = "\xff";
    status = ferropy_finance_defaulted_text(false, invalid, 1, &text, &error);
    show_bytes("defaulted_text_omitted", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_defaulted_text(true, "given", 5, &text, &error);
    show_bytes("defaulted_text_given", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_defaulted_text(true, NULL, 3, &text, &error);
    status_line("defaulted_text_null", status, message);
    status = ferropy_finance_defaulted_text(true, invalid, 1, &text, &error);
    status_line("defaulted_text_invalid", status, message);

    status = ferropy_finance_optional_default_integer(false, false, 0, &integer_value, NULL);
    integer_status("optional_default_integer_omitted", status, integer_value);
    status = ferropy_finance_optional_default_integer(true, false, 0, &integer_value, NULL);
    integer_status("optional_default_integer_none", status, integer_value);
    status = ferropy_finance_optional_default_integer(true, true, 5, &integer_value, NULL);
    integer_status("optional_default_integer_value", status, integer_value);

    status = ferropy_finance_optional_default_float(false, false, 0.0, &float_value, NULL);
    float_bits_line("optional_default_float_omitted", status, float_value);
    status = ferropy_finance_optional_default_float(true, false, 0.0, &float_value, NULL);
    float_bits_line("optional_default_float_none", status, float_value);
    status = ferropy_finance_optional_default_float(true, true, 2.0, &float_value, NULL);
    float_bits_line("optional_default_float_value", status, float_value);

    status = ferropy_finance_optional_default_bool(false, false, false, &text, &error);
    show_bytes("optional_default_bool_omitted", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_optional_default_bool(true, false, false, &text, &error);
    show_bytes("optional_default_bool_none", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_optional_default_bool(true, true, false, &text, &error);
    show_bytes("optional_default_bool_value", status, (const unsigned char *)buffer, text.required - 1);

    status = ferropy_finance_optional_default_text(false, false, NULL, 0, &text, &error);
    show_bytes("optional_default_text_omitted", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_optional_default_text(true, false, NULL, 0, &text, &error);
    show_bytes("optional_default_text_none", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_optional_default_text(true, true, "xy", 2, &text, &error);
    show_bytes("optional_default_text_value", status, (const unsigned char *)buffer, text.required - 1);

    status = ferropy_finance_optional_none_default(true, 4, &integer_value, NULL);
    integer_status("optional_none_default_value", status, integer_value);
    status = ferropy_finance_optional_none_default(false, 0, &integer_value, NULL);
    integer_status("optional_none_default_none", status, integer_value);

    status = ferropy_finance_expression_none_default(false, false, 0, &text, &error);
    show_bytes("expression_none_default_omitted", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_expression_none_default(true, false, 0, &text, &error);
    show_bytes("expression_none_default_none", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_expression_none_default(true, true, 4, &text, &error);
    show_bytes("expression_none_default_value", status, (const unsigned char *)buffer, text.required - 1);

    status = ferropy_finance_float_default(false, 0.0, &text, &error);
    show_bytes("float_default_omitted", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_float_default(true, 2.5, &text, &error);
    show_bytes("float_default_given", status, (const unsigned char *)buffer, text.required - 1);

    status = ferropy_finance_integer_default(false, 0, &text, &error);
    show_bytes("integer_default_omitted", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_integer_default(true, 5, &text, &error);
    show_bytes("integer_default_given", status, (const unsigned char *)buffer, text.required - 1);

    status = ferropy_finance_big_default(false, 0, &text, &error);
    show_bytes("big_default_omitted", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_big_default(true, 5, &text, &error);
    show_bytes("big_default_given", status, (const unsigned char *)buffer, text.required - 1);

    status = ferropy_finance_counted_default(false, 0, &integer_value, NULL);
    integer_status("counted_default_first", status, integer_value);
    status = ferropy_finance_counted_default(false, 0, &integer_value, NULL);
    integer_status("counted_default_second", status, integer_value);
    status = ferropy_finance_id_counter(&integer_value, NULL);
    integer_status("id_counter", status, integer_value);

    status = ferropy_finance_rebound_default(false, 0, &integer_value, NULL);
    integer_status("rebound_default_omitted", status, integer_value);
    status = ferropy_finance_rebound_default(true, 5, &integer_value, NULL);
    integer_status("rebound_default_given", status, integer_value);

    status = ferropy_finance_mixed_defaults(1, true, 20, true, 30, true, 40, 50, &text, &error);
    show_bytes("mixed_defaults_all", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_mixed_defaults(1, false, 0, false, 0, false, 0, 50, &text, &error);
    show_bytes("mixed_defaults_omitted", status, (const unsigned char *)buffer, text.required - 1);

    status = ferropy_finance_names_default(false, 0, false, 0, false, false, 0, &text, &error);
    show_bytes("names_default_omitted", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_names_default(true, 10, true, 20, true, true, 30, &text, &error);
    show_bytes("names_default_given", status, (const unsigned char *)buffer, text.required - 1);

    status = ferropy_finance_tagged("x", 1, false, NULL, 0, &text, &error);
    show_bytes("tagged_omitted", status, (const unsigned char *)buffer, text.required - 1);
    status = ferropy_finance_tagged(invalid, 1, false, NULL, 0, &text, &error);
    status_line("tagged_invalid", status, message);
}

static void strings(void) {
    round_trips();
    invalid_arguments();
    capacities();
    takes();
    text_exception();
    argument_in_error_buffer();
    names();
    short_count(1);
}

static void after_thread(void) {
    char buffer[32];
    Ferropy_finance_String result = {buffer, sizeof(buffer), 0};
    uint32_t status = ferropy_finance_take_string(&result, NULL);
    show_bytes("after_thread", status, (const unsigned char *)buffer, result.required - 1);
}

typedef uint32_t (*FloatResult)(double *, Ferropy_finance_Error *);

static void conversions(void) {
    FloatResult functions[] = {
        ferropy_finance_integer_result,
        ferropy_finance_huge_integer_result,
        ferropy_finance_boolean_result,
    };
    for (size_t index = 0; index < sizeof(functions) / sizeof(functions[0]); index++) {
        char buffer[128];
        Ferropy_finance_Error error = {buffer, sizeof(buffer), 0};
        double value = 123.5;
        uint32_t status = functions[index](&value, &error);
        assert(value == 123.5);
        assert(error.required == strlen(buffer) + 1);
        printf("conversion:%u:%s\n", (unsigned)status, buffer);
    }
}

static void another_thread(void) {
    char buffer[256];
    Ferropy_finance_Error error = {buffer, sizeof(buffer), 0};
    bool value = false;
    uint32_t status = ferropy_finance_negate(false, &value, &error);
    assert(!value);
    fprintf(stderr, "thread:%u:%s\n", (unsigned)status, buffer);
    char text[32];
    Ferropy_finance_String result = {text, sizeof(text), 0};
    Ferropy_finance_Error take_error = {buffer, sizeof(buffer), 0};
    status = ferropy_finance_take_string(&result, &take_error);
    assert(result.required == 0);
    fprintf(stderr, "thread_take:%u:%s\n", (unsigned)status, buffer);
}

#ifdef _WIN32
static DWORD WINAPI thread_entry(LPVOID unused) {
    (void)unused;
    another_thread();
    return 0;
}
#else
static void *thread_entry(void *unused) {
    (void)unused;
    another_thread();
    return NULL;
}
#endif

/* The module's code has not run yet, so reading the default must run it. */
static void first_call(void) {
    int64_t value = 0;
    uint32_t status = ferropy_finance_counted_default(false, 0, &value, NULL);
    assert(status == FERROPY_FINANCE_OK);
    assert(value == 1);
}

int main(void) {
    first_call();
    scalar_results();
    bool named_result = false;
    assert(ferropy_finance_parameter_names(true, true, true, true, true, true, true, true,
                                           true, true, true, true, true, true, true, true,
                                           true, true, true, &named_result, NULL) == FERROPY_FINANCE_OK);
    assert(named_result);
    conversions();
    integer_results();
    integer_conversions();
    exceptions();
    optionals();
    defaults();
    uint32_t status = ferropy_finance_identity(1.0, NULL, NULL);
    assert(status == FERROPY_FINANCE_INVALID_ARGUMENT);
    strings();
#ifdef _WIN32
    HANDLE thread = CreateThread(NULL, 0, thread_entry, NULL, 0, NULL);
    assert(thread != NULL);
    assert(WaitForSingleObject(thread, INFINITE) == WAIT_OBJECT_0);
    assert(CloseHandle(thread));
#else
    pthread_t thread;
    assert(pthread_create(&thread, NULL, thread_entry, NULL) == 0);
    assert(pthread_join(thread, NULL) == 0);
#endif
    after_thread();
    return 0;
}
