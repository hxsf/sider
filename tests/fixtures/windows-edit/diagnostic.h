// Local message counts only. Keep raw keys, message payloads and text out of the tally.
#ifndef CLIPLOOM_EDIT_DIAGNOSTIC_H
#define CLIPLOOM_EDIT_DIAGNOSTIC_H

#include <string.h>

enum Role { ROLE_REJECT, ROLE_A, ROLE_AC, ROLE_B };
enum Match { MATCH_EMPTY, MATCH_FIRST, MATCH_SECOND, MATCH_OTHER };

// No handles or text. Each EDIT has its own counters and nesting state.
typedef struct {
    enum Match value;
    int focused, active;
} PasteSample;

typedef struct {
    unsigned in_focus, in_active, out_focus, out_active, done;
    unsigned via22, nested, inside, empty;
    unsigned depth, char_depth;
    int candidate;
} PasteTally;

typedef struct {
    unsigned v, off, repeat, system_v, plain_ctrl_v, no_ctrl, alt, extra;
    unsigned chars, pastes, changes, hits, visits;
    enum Match previous;
    PasteTally paste;
} Tally;

static enum Role diagnostic_role(int enabled, const char *args) {
    if (!enabled) return ROLE_REJECT;
    if (!strcmp(args, "--isolated --diagnose A")) return ROLE_A;
    if (!strcmp(args, "--isolated --diagnose AC")) return ROLE_AC;
    if (!strcmp(args, "--isolated --diagnose B")) return ROLE_B;
    return ROLE_REJECT;
}

static void count_v(Tally *t, int focused, int ctrl, int alt, int extra,
                    int system_key, int repeat) {
    if (!focused) {
        ++t->off;
        return;
    }
    ++t->v;
    if (!ctrl) ++t->no_ctrl;
    if (alt) ++t->alt;
    if (extra) ++t->extra;
    if (system_key) ++t->system_v;
    if (repeat) ++t->repeat;
    if (ctrl && !alt && !extra && !system_key) ++t->plain_ctrl_v;
}

// EN_CHANGE can be nested inside WM_PASTE, itself nested inside WM_CHAR.
// Count an observed transition once, even if all three report the same value.
static void observe(Tally *t, enum Match value, int active) {
    if (active && t->previous == MATCH_SECOND && value == MATCH_FIRST) ++t->hits;
    t->previous = value;
}

// Keep the message boundary separate from the existing adjacent-state
// comparison. In particular, an empty EN_CHANGE must still break a hit.
static void paste_begin(PasteTally *p, PasteSample before) {
    if (before.focused) ++p->in_focus;
    if (before.active) ++p->in_active;
    if (p->char_depth) ++p->via22;
    if (p->depth) {
        ++p->nested;
        p->candidate = 0; // Neither overlapping call gets completion credit.
    } else {
        p->candidate = before.focused && before.active && before.value == MATCH_SECOND;
    }
    ++p->depth;
}

static void paste_change(PasteTally *p, enum Match value) {
    if (!p->depth) return;
    ++p->inside;
    if (value == MATCH_EMPTY) ++p->empty;
}

static void paste_end(PasteTally *p, PasteSample after) {
    if (!p->depth) return; // A new F4 trial cleared the counters.
    if (after.focused) ++p->out_focus;
    if (after.active) ++p->out_active;
    if (--p->depth == 0) {
        if (p->candidate && after.focused && after.active && after.value == MATCH_FIRST)
            ++p->done;
        p->candidate = 0;
    }
}

#endif
