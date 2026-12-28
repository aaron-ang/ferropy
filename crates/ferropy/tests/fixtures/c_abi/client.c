#include "finance.h"

#include <assert.h>
#include <inttypes.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#ifdef _WIN32
#include <windows.h>
#else
#include <pthread.h>
#endif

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

    status = ferropy_finance_integer_names(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, &value, NULL);
    integer_status("integer_names", status, value);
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
    return 0;
}
