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

int main(void) {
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
