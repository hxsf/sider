// Portable checks for the tally only. No desktop, simulated input or clipboard.
#include "diagnostic.h"
#include <assert.h>

static void changed(Tally *t, enum Match value) {
    ++t->changes;
    observe(t, value, 1);
    paste_change(&t->paste, value);
}

static void test_intermediate_empty(void) {
    Tally a = {0}, c = {0};
    PasteTally *p = &a.paste;
    a.previous = MATCH_SECOND;
    ++p->char_depth;
    paste_begin(p, (PasteSample){MATCH_SECOND, 1, 1});
    changed(&a, MATCH_EMPTY);
    changed(&a, MATCH_FIRST);
    observe(&a, MATCH_FIRST, 1); // WM_PASTE return
    paste_end(p, (PasteSample){MATCH_FIRST, 1, 1});
    --p->char_depth;
    observe(&a, MATCH_FIRST, 1); // WM_CHAR(22) return
    assert(a.hits == 0 && a.changes == 2 && a.previous == MATCH_FIRST);
    assert(p->in_focus == 1 && p->in_active == 1);
    assert(p->out_focus == 1 && p->out_active == 1 && p->done == 1);
    assert(!p->depth && !p->nested && p->inside == 2 && p->empty == 1 && p->via22 == 1);
    assert(!c.changes && !c.paste.inside && !c.paste.done);

    // A second message finding the same text never gets another completion.
    paste_begin(p, (PasteSample){MATCH_FIRST, 1, 1});
    paste_end(p, (PasteSample){MATCH_FIRST, 1, 1});
    assert(p->in_focus == 2 && p->done == 1 && p->via22 == 1);
    changed(&a, MATCH_EMPTY); // outside WM_PASTE
    assert(a.changes == 3 && p->inside == 2 && p->empty == 1);
}

static void test_independent_counts(void) {
    Tally t = {0};
    t.previous = MATCH_SECOND;
    PasteTally *p = &t.paste;
    PasteSample before = {MATCH_SECOND, 1, 1};
    PasteSample after = {MATCH_FIRST, 1, 1};
    paste_begin(p, before);
    changed(&t, MATCH_FIRST);
    observe(&t, MATCH_FIRST, 1);
    paste_end(p, after);
    assert(t.hits == 1 && t.changes == 1 && p->done == 1);
    assert(p->inside == 1 && !p->via22 && !p->empty);

    // A boundary sample is deliberately not a legacy observation.
    paste_begin(p, before);
    assert(t.previous == MATCH_FIRST);
    observe(&t, MATCH_FIRST, 1);
    paste_end(p, after);
    assert(t.hits == 1 && t.changes == 1 && p->done == 2);

    paste_begin(p, before);
    paste_begin(p, before);
    changed(&t, MATCH_EMPTY);
    paste_end(p, after);
    paste_end(p, after);
    assert(!p->depth && p->nested == 1 && p->done == 2);
    assert(p->inside == 2 && p->empty == 1);
    paste_begin(p, before);
    paste_end(p, after);
    assert(p->done == 3);
}

static void test_endpoints(void) {
    for (int mask = 0; mask < 16; ++mask) {
        PasteTally p = {0};
        paste_begin(&p, (PasteSample){MATCH_SECOND, mask & 1, mask & 2});
        paste_end(&p, (PasteSample){MATCH_FIRST, mask & 4, mask & 8});
        assert(p.in_focus == !!(mask & 1) && p.in_active == !!(mask & 2));
        assert(p.out_focus == !!(mask & 4) && p.out_active == !!(mask & 8));
        assert(p.done == (unsigned)(mask == 15));
    }
    PasteTally p = {0};
    paste_begin(&p, (PasteSample){MATCH_EMPTY, 1, 1});
    paste_end(&p, (PasteSample){MATCH_OTHER, 1, 1});
    paste_begin(&p, (PasteSample){MATCH_SECOND, 1, 1});
    paste_end(&p, (PasteSample){MATCH_EMPTY, 1, 1});
    assert(p.done == 0 && p.empty == 0);
}

int main(void) {
    test_intermediate_empty();
    test_independent_counts();
    test_endpoints();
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
