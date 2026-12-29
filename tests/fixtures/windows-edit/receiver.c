// Manual, disposable desktop only. No clipboard APIs, global hooks, synthetic
// key events or files. Copy and paste are handled by the ordinary EDIT control.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

typedef struct {
    HWND edit, label;
    WNDPROC original;
    unsigned keys, pastes, hits, visits;
} Field;

static HWND window, help;
static Field first, sibling;
static BOOL secondary, timer_returned;
static unsigned trial, phase, redirect;
static WCHAR expected[32], baseline[32];

// Only inspect our own A field. No pasted or typed text goes into diagnostics.
enum { OTHER, EXPECTED, BASELINE };
static int value(void) {
    if (secondary || !trial) return OTHER;
    WCHAR text[32] = {0};
    GetWindowTextW(first.edit, text, 32);
    int result = !wcscmp(text, expected) ? EXPECTED :
                 !wcscmp(text, baseline) ? BASELINE : OTHER;
    SecureZeroMemory(text, sizeof text);
    return result;
}

static void report(Field *field) {
    if (!field->edit) return;
    BOOL target = field == &first && !secondary;
    const WCHAR *state = GetWindowTextLengthW(field->edit) ? L"other" : L"empty";
    if (target && trial) {
        int observed = value();
        if (observed == EXPECTED) state = L"first";
        if (observed == BASELINE) state = L"second";
    }
    WCHAR line[160];
    swprintf(line, 160, L"%lc   Ctrl+V %u   WM_PASTE %u   hits %u   focus %u   now %ls",
             field == &sibling ? L'C' : secondary ? L'B' : L'A',
             field->keys, field->pastes, field->hits, field->visits, state);
    SetWindowTextW(field->label, line);
}

static void refresh(void) {
    report(&first);
    report(&sibling);
    if (secondary) return;
    WCHAR line[160];
    swprintf(line, 160, L"#%u   F2 first   F3 second   F9 check   %ls",
             trial, !sibling.edit ? L"" :
             redirect == 1 ? L"armed C" : redirect == 2 ? L"armed C then A" :
             timer_returned ? L"timer returned to A" : L"F6 C   F7 C then A");
    SetWindowTextW(help, line);
}

static void prepare(BOOL next) {
    if (next) {
        KillTimer(window, 1);
        redirect = 0;
        timer_returned = FALSE;
        ++trial;
        first.keys = first.pastes = first.hits = first.visits = 0;
        sibling.keys = sibling.pastes = sibling.hits = sibling.visits = 0;
        swprintf(expected, 32, L"%08u", 2 * trial);
        swprintf(baseline, 32, L"%08u", 2 * trial + 1);
        if (sibling.edit) SetWindowTextW(sibling.edit, L"");
    }
    if (!trial) return;
    phase = next ? 1 : 2;
    SetFocus(first.edit);
    SetWindowTextW(first.edit, next ? expected : baseline);
    SendMessageW(first.edit, EM_SETSEL, 0, -1);
    refresh();
}

static LRESULT CALLBACK edit_proc(HWND h, UINT msg, WPARAM key, LPARAM data) {
    Field *field = h == sibling.edit ? &sibling : &first;
    if (msg == WM_KEYDOWN && GetFocus() == h) {
        if (key == VK_F9) { refresh(); return 0; }
        if (!secondary && !(data & (1L << 30))) {
            if (key == VK_F2 || key == VK_F3) {
                prepare(key == VK_F2);
                return 0;
            }
            if (h == first.edit && sibling.edit && phase == 2 &&
                (key == VK_F6 || key == VK_F7)) {
                redirect = key == VK_F6 ? 1 : 2;
                refresh();
                return 0;
            }
        }
        if (key == 'V' && GetKeyState(VK_CONTROL) < 0 && GetKeyState(VK_MENU) >= 0)
            ++field->keys;
    }
    // Count after the control processes WM_PASTE. A Ctrl+V alone does not
    // establish that the control accepted anything.
    LRESULT result = CallWindowProcW(field->original, h, msg, key, data);
    if (msg == WM_SETFOCUS) ++field->visits;
    if (msg == WM_PASTE) {
        ++field->pastes;
        if (!secondary && h == first.edit && phase == 2 && GetFocus() == h &&
            GetActiveWindow() == window && value() == EXPECTED) ++field->hits;
    }
    // Avoid synchronous label updates during focus handoff and key dispatch.
    if (msg == WM_SETFOCUS || msg == WM_PASTE || (msg == WM_KEYDOWN && key == 'V'))
        SetTimer(window, 2, 180, NULL);
    return result;
}

static LRESULT CALLBACK parent_proc(HWND h, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == WM_SETFOCUS && first.edit) {
        unsigned mode = redirect;
        redirect = 0;
        SetFocus(mode ? sibling.edit : first.edit);
        if (mode == 2) SetTimer(h, 1, 80, NULL);
        return 0;
    }
    if (msg == WM_TIMER && wp == 1) {
        KillTimer(h, 1);
        if (GetActiveWindow() == h && GetFocus() == sibling.edit) {
            SetFocus(first.edit);
            timer_returned = GetFocus() == first.edit;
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
    field->label = control(L"STATIC", 0, y, 24);
    field->edit = control(L"EDIT", WS_BORDER | ES_MULTILINE | ES_WANTRETURN, y + 26, 72);
    if (!field->label || !field->edit) return FALSE;
    SendMessageW(field->edit, EM_SETLIMITTEXT, 64, 0);
    field->original = (WNDPROC)SetWindowLongPtrW(field->edit, GWLP_WNDPROC, (LONG_PTR)edit_proc);
    return field->original != NULL;
}

int WINAPI WinMain(HINSTANCE instance, HINSTANCE previous, LPSTR args, int show) {
    (void)previous;
    char gate[2];
    if (GetEnvironmentVariableA("CLIPLOOM_DISPOSABLE_DESKTOP", gate, 2) != 1 ||
        gate[0] != '1') return 2;
    secondary = !strcmp(args, "--isolated B");
    BOOL pair = !strcmp(args, "--isolated AC");
    if (!secondary && !pair && strcmp(args, "--isolated A")) return 2;

    WNDCLASSW wc = {0};
    wc.hInstance = instance;
    wc.lpfnWndProc = parent_proc;
    wc.lpszClassName = L"Cliploom.Test.Receiver";
    wc.hCursor = LoadCursorW(NULL, MAKEINTRESOURCEW(32512));
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    if (!RegisterClassW(&wc)) return 1;
    window = CreateWindowExW(0, wc.lpszClassName,
        secondary ? L"EDIT probe B" : pair ? L"EDIT probe AC" : L"EDIT probe A",
        WS_OVERLAPPEDWINDOW, secondary ? 635 : 0, 10, 630, 335,
        NULL, NULL, instance, NULL);
    if (!window) return 1;
    help = control(L"STATIC", 0, 6, 28);
    if (!help || !add_field(&first, 40) || (pair && !add_field(&sibling, 156))) return 1;
    if (secondary) SetWindowTextW(help, L"Other window. Counts accumulate until closed.");
    refresh();
    ShowWindow(window, show);
    MSG message;
    while (GetMessageW(&message, NULL, 0, 0) > 0) {
        TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    return 0;
}
