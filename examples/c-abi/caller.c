#include <stdio.h>

#include "finance.h"

int main(void) {
    char message[128];
    Ferropy_finance_Error error = {message, sizeof(message), 0};
    double tax = 0.0;
    bool eligible = false;

    /* A false given_rate uses the default rate from Python. */
    if (ferropy_finance_calculate_tax(125.0, false, 0.0, &tax, &error) != FERROPY_FINANCE_OK) {
        fprintf(stderr, "%s\n", message);
        return 1;
    }
    if (ferropy_finance_eligible(125.0, &eligible, &error) != FERROPY_FINANCE_OK) {
        fprintf(stderr, "%s\n", message);
        return 1;
    }
    printf("Tax: %.1f\n", tax);
    printf("Eligible: %s\n", eligible ? "yes" : "no");
    return 0;
}
