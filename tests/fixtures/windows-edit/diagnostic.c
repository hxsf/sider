// A separate, instrumented Unicode EDIT receiver. The archived receiver.c stays
// unchanged. Only the controls we create here are observed. No hooks or files.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <wchar.h>
#include "diagnostic.h"

typedef struct {
    HWND edit, label;
    WNDPROC original;
    Tally tally;
} Field;

static Field a, c;
static HWND window, help;
static enum Role role;
static unsigned trial, redirect;
static BOOL prepared, armed, returned;
static WCHAR expected[32], baseline[32];

static enum Match value(Field *field) {
    int length = GetWindowTextLengthW(field->edit);
    if (!length) return MATCH_EMPTY;
    // Only A compares text. B and C never need more than the empty state.
    if (role == ROLE_B || field != &a || !trial) return MATCH_OTHER;
    if ((size_t)length != wcslen(expected) && (size_t)length != wcslen(baseline))
        return MATCH_OTHER;
    WCHAR text[32] = {0};
    GetWindowTextW(field->edit, text, 32);
    enum Match result = !wcscmp(text, expected) ? MATCH_FIRST :
                        !wcscmp(text, baseline) ? MATCH_SECOND : MATCH_OTHER;
    SecureZeroMemory(text, sizeof text);
    return result;
}

static void sample(Field *field) {
    BOOL active = GetFocus() == field->edit && GetActiveWindow() == window;
    observe(&field->tally, value(field), active);
}

static void report(Field *field) {
    if (!field->edit) return;
    const WCHAR *names[] = {L"empty", L"first", L"second", L"other"};
    Tally *t = &field->tally;
    WCHAR line[320];
    swprintf(line, 320,
        L"%lc   V %u   off %u   repeat %u   sys %u   Ctrl+V %u\r\n"
        L"noCtrl %u   Alt %u   extra %u   WM_CHAR(22) %u\r\n"
        L"WM_PASTE %u   edits %u   hits %u   focus %u   now %ls",
        field == &c ? L'C' : role == ROLE_B ? L'B' : L'A',
        t->v, t->off, t->repeat, t->system_v, t->plain_ctrl_v,
        t->no_ctrl, t->alt, t->extra, t->chars, t->pastes, t->changes,
        t->hits, t->visits, names[value(field)]);
    SetWindowTextW(field->label, line);
}

static void refresh(void) {
    report(&a);
    report(&c);
    if (role == ROLE_B) return;
    WCHAR line[160];
    swprintf(line, 160, L"#%u   F2 first   F3 second   F4 arm   F9 check\r\n%ls",
        trial, !armed ? L"not armed" : redirect == 1 ? L"armed C" :
        redirect == 2 ? L"armed C then A" : returned ? L"timer returned to A" :
        c.edit ? L"armed   F6 C   F7 C then A" : L"armed");
    SetWindowTextW(help, line);
}

static void prepare(WPARAM key) {
    if (key == VK_F2) {
        KillTimer(window, 1);
        armed = prepared = returned = FALSE;
        redirect = 0;
        ++trial;
        swprintf(expected, 32, L"%08u", 2 * trial);
        swprintf(baseline, 32, L"%08u", 2 * trial + 1);
        if (c.edit) SetWindowTextW(c.edit, L"");
    } else if (!trial || armed) {
        return; // Never reset a live trial with F3/F4.
    } else if (key == VK_F4) {
        DWORD start = 0, end = 0;
        SendMessageW(a.edit, EM_GETSEL, (WPARAM)&start, (LPARAM)&end);
        if (!prepared || GetFocus() != a.edit || value(&a) != MATCH_SECOND ||
            start != 0 || end != wcslen(baseline) ||
            (c.edit && value(&c) != MATCH_EMPTY)) return;
        Tally clear = {0};
        a.tally = c.tally = clear;
        a.tally.previous = MATCH_SECOND;
        armed = TRUE;
        refresh();
        return;
    }
    prepared = key == VK_F3;
    SetFocus(a.edit);
    SetWindowTextW(a.edit, prepared ? baseline : expected);
    SendMessageW(a.edit, EM_SETSEL, 0, -1);
    refresh();
}

static LRESULT CALLBACK edit_proc(HWND h, UINT msg, WPARAM key, LPARAM data) {
    Field *field = h == c.edit ? &c : &a;
    if (msg == WM_KEYDOWN && key >= VK_F2 && key <= VK_F9 &&
        GetFocus() == h && !(data & (1L << 30))) {
        if (key == VK_F9) { refresh(); return 0; }
        if (role != ROLE_B && (key == VK_F2 || key == VK_F3 || key == VK_F4)) {
            prepare(key);
            return 0;
        }
        if (h == a.edit && c.edit && armed && (key == VK_F6 || key == VK_F7)) {
            redirect = key == VK_F6 ? 1 : 2;
            refresh();
            return 0;
        }
    }
    BOOL v = armed && (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) && key == 'V';
    BOOL character = armed && msg == WM_CHAR && key == 22;
    BOOL paste = armed && msg == WM_PASTE;
    BOOL visit = armed && msg == WM_SETFOCUS;
    if (v) {
        BOOL focused = GetFocus() == h;
        // Keep the modifier probes in the same order across toolchains.
        BOOL ctrl = focused && GetKeyState(VK_CONTROL) < 0;
        BOOL alt = focused && GetKeyState(VK_MENU) < 0;
        BOOL extra = focused && (GetKeyState(VK_SHIFT) < 0 || GetKeyState(VK_LWIN) < 0 ||
                                 GetKeyState(VK_RWIN) < 0);
        count_v(&field->tally, focused, ctrl, alt, extra,
            msg == WM_SYSKEYDOWN, (data & (1L << 30)) != 0 || LOWORD(data) > 1);
    }
    if (character) ++field->tally.chars;
    if (paste) ++field->tally.pastes;
    if (visit) ++field->tally.visits;
    LRESULT result = CallWindowProcW(field->original, h, msg, key, data);
    if (paste || character) sample(field);
    if (v || paste || character || visit) SetTimer(window, 2, 180, NULL);
    return result;
}

static LRESULT CALLBACK parent_proc(HWND h, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == WM_COMMAND && armed && HIWORD(wp) == EN_CHANGE && lp) {
        Field *field = (HWND)lp == a.edit ? &a : (HWND)lp == c.edit ? &c : NULL;
        if (field) {
            ++field->tally.changes;
            sample(field);
            SetTimer(h, 2, 180, NULL);
        }
    }
    if (msg == WM_SETFOCUS && a.edit) {
        unsigned mode = redirect;
        redirect = 0;
        SetFocus(mode ? c.edit : a.edit);
        if (mode == 2) SetTimer(h, 1, 80, NULL);
        return 0;
    }
    if (msg == WM_TIMER && wp == 1) {
        KillTimer(h, 1);
        if (GetActiveWindow() == h && c.edit && GetFocus() == c.edit) {
            SetFocus(a.edit);
            returned = GetFocus() == a.edit;
        }
        return 0;
    }
    if (msg == WM_TIMER && wp == 2) {
        KillTimer(h, 2);
        refresh();
        return 0;
    }
    if (msg == WM_DESTROY) { PostQuitMessage(0); return 0; }
    return DefWindowProcW(h, msg, wp, lp);
}

static HWND control(const WCHAR *kind, DWORD style, int y, int height) {
    return CreateWindowExW(0, kind, L"", WS_VISIBLE | WS_CHILD | style,
        8, y, 588, height, window, NULL, GetModuleHandleW(NULL), NULL);
}

static BOOL add_field(Field *field, int y) {
    field->label = control(L"STATIC", 0, y, 80);
    field->edit = control(L"EDIT", WS_BORDER | ES_MULTILINE | ES_WANTRETURN, y + 82, 72);
    if (!field->label || !field->edit) return FALSE;
    SendMessageW(field->edit, EM_SETLIMITTEXT, 64, 0);
    field->original = (WNDPROC)SetWindowLongPtrW(field->edit, GWLP_WNDPROC, (LONG_PTR)edit_proc);
    return field->original != NULL;
}

int WINAPI WinMain(HINSTANCE instance, HINSTANCE previous, LPSTR args, int show) {
    (void)previous;
    char gate[2];
    role = diagnostic_role(GetEnvironmentVariableA("CLIPLOOM_DISPOSABLE_DESKTOP", gate, 2) == 1
                           && gate[0] == '1', args);
    if (role == ROLE_REJECT) return 2;
    WNDCLASSW wc = {0};
    wc.hInstance = instance;
    wc.lpfnWndProc = parent_proc;
    wc.lpszClassName = L"Cliploom.Test.Diagnostic";
    wc.hCursor = LoadCursorW(NULL, MAKEINTRESOURCEW(32512));
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    if (!RegisterClassW(&wc)) return 1;
    window = CreateWindowExW(0, wc.lpszClassName,
        role == ROLE_B ? L"EDIT diagnostic B" :
        role == ROLE_AC ? L"EDIT diagnostic AC" : L"EDIT diagnostic A",
        WS_OVERLAPPEDWINDOW, role == ROLE_B ? 635 : 0, 10, 630, 435,
        NULL, NULL, instance, NULL);
    if (!window) return 1;
    help = control(L"STATIC", 0, 6, 48);
    if (!help || !add_field(&a, 60) || (role == ROLE_AC && !add_field(&c, 227))) return 1;
    if (role == ROLE_B) {
        SetWindowTextW(help, L"Other window. Counts accumulate until closed. F9 check.");
        armed = TRUE;
    }
    refresh();
    ShowWindow(window, show);
    MSG message;
    int status;
    while ((status = GetMessageW(&message, NULL, 0, 0)) > 0) {
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    return status < 0 ? 1 : 0;
}
