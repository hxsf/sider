// Portable checks for the tally only. No desktop, simulated input or clipboard.
#include "diagnostic.h"
#include <assert.h>

int main(void) {
    assert(diagnostic_role(0, "--isolated --diagnose A") == ROLE_REJECT);
    assert(diagnostic_role(1, "--isolated A") == ROLE_REJECT);
    assert(diagnostic_role(1, "--isolated --diagnose AC extra") == ROLE_REJECT);
    assert(diagnostic_role(1, "--isolated --diagnose A") == ROLE_A);
    assert(diagnostic_role(1, "--isolated --diagnose AC") == ROLE_AC);
    assert(diagnostic_role(1, "--isolated --diagnose B") == ROLE_B);

    Tally t = {0};
    count_v(&t, 0, 1, 0, 0, 0, 0);
    assert(t.off == 1 && t.v == 0 && t.plain_ctrl_v == 0);
    count_v(&t, 1, 0, 0, 0, 0, 0);
    count_v(&t, 1, 1, 1, 0, 1, 0);
    count_v(&t, 1, 1, 0, 1, 0, 1);
    assert(t.v == 3 && t.no_ctrl == 1 && t.alt == 1 && t.extra == 1);
    assert(t.repeat == 1 && t.system_v == 1 && t.plain_ctrl_v == 0);
    count_v(&t, 1, 1, 0, 0, 0, 0);
    assert(t.v == 4 && t.plain_ctrl_v == 1 && t.hits == 0);

    observe(&t, MATCH_SECOND, 1);
    observe(&t, MATCH_FIRST, 1);
    observe(&t, MATCH_FIRST, 1);
    observe(&t, MATCH_FIRST, 1);
    assert(t.hits == 1);
    observe(&t, MATCH_SECOND, 1);
    observe(&t, MATCH_FIRST, 0); // Regaining focus cannot credit a prior transition.
    observe(&t, MATCH_FIRST, 1);
    assert(t.hits == 1);
    observe(&t, MATCH_OTHER, 1);
    observe(&t, MATCH_FIRST, 1);
    assert(t.hits == 1);
    observe(&t, MATCH_SECOND, 1);
    observe(&t, MATCH_FIRST, 1);
    assert(t.hits == 2);
    return 0;
}
