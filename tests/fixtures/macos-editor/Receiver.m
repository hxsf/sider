// Guest-only receiving editor. No event monitor, key injection, AX, or clipboard polling.
#import <Cocoa/Cocoa.h>
#include <fcntl.h>
#include <pwd.h>
#include <sys/stat.h>
#include <unistd.h>

static NSString *const SyntheticMarker = @"  Cliploom-B29-Target  ";
static NSString *const Trimmed = @"Cliploom-B29-Target";
static NSString *const Link = @"https://example.com/guide?id=42&utm_source=newsletter#install";
static NSString *const Clean = @"https://example.com/guide?id=42#install";
static NSString *const Markdown = @"[Guide](https://example.com/guide?id=42#install)";

@interface View : NSView
@end
@implementation View
- (BOOL)isFlipped { return YES; }
@end

@class Receiver;
@interface Field : NSTextView
@property (nonatomic, weak) Receiver *owner;
@property (nonatomic) NSUInteger pastes, edits, completed;
- (void)reset;
- (NSString *)summary:(NSString *)name;
@end

@interface Receiver : NSObject <NSApplicationDelegate, NSWindowDelegate>
@property (nonatomic) FILE *logFile;
@property (nonatomic, strong) NSWindow *window;
@property (nonatomic, strong) Field *a, *b;
@property (nonatomic, weak) Field *current;
@property (nonatomic, strong) NSTextField *header, *aCounts, *bCounts, *status;
@property (nonatomic) NSUInteger sequence, resets, markers, links, failures;
@property (nonatomic) BOOL ready;
- (void)record;
@end

@implementation Field
- (BOOL)becomeFirstResponder {
    BOOL ok = [super becomeFirstResponder];
    if (ok) {
        self.owner.current = self;
        [self.owner record];
    }
    return ok;
}
- (void)paste:(id)sender {
    self.pastes++;
    [self.owner record];
    [super paste:sender];
    self.completed++;
    [self.owner record];
}
- (void)didChangeText {
    [super didChangeText];
    self.edits++;
    [self.owner record];
}
- (void)reset {
    self.string = @"";
    self.pastes = self.edits = self.completed = 0;
}
- (NSString *)summary:(NSString *)name {
    NSString *s = self.string;
    return [NSString stringWithFormat:
        @"%@ paste=%lu done=%lu edits=%lu raw=%d trim=%d url=%d clean=%d md=%d empty=%d",
        name, (unsigned long)self.pastes, (unsigned long)self.completed,
        (unsigned long)self.edits, [s isEqualToString:SyntheticMarker], [s isEqualToString:Trimmed],
        [s isEqualToString:Link], [s isEqualToString:Clean], [s isEqualToString:Markdown],
        s.length == 0];
}
@end

@implementation Receiver
- (NSTextField *)label:(NSRect)frame size:(CGFloat)size bold:(BOOL)bold {
    NSTextField *l = [NSTextField labelWithString:@""];
    l.frame = frame;
    l.font = [NSFont monospacedSystemFontOfSize:size weight:bold ? NSFontWeightSemibold : NSFontWeightRegular];
    [self.window.contentView addSubview:l];
    return l;
}
- (void)button:(NSString *)label x:(CGFloat)x width:(CGFloat)width action:(SEL)action {
    NSButton *b = [NSButton buttonWithTitle:label target:self action:action];
    b.frame = NSMakeRect(x, 49, width, 34);
    b.refusesFirstResponder = YES;
    b.font = [NSFont systemFontOfSize:14 weight:NSFontWeightMedium];
    [self.window.contentView addSubview:b];
}
- (Field *)editor:(CGFloat)y {
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(20, y, 700, 77)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    NSSize size = scroll.contentSize;
    Field *f = [[Field alloc] initWithFrame:NSMakeRect(0, 0, size.width, size.height)];
    f.owner = self;
    f.font = [NSFont monospacedSystemFontOfSize:16 weight:NSFontWeightRegular];
    f.textContainerInset = NSMakeSize(9, 9);
    f.editable = YES;
    f.selectable = YES;
    f.richText = NO;
    f.importsGraphics = NO;
    f.allowsUndo = NO;
    f.automaticLinkDetectionEnabled = NO;
    f.automaticSpellingCorrectionEnabled = NO;
    f.automaticTextReplacementEnabled = NO;
    f.automaticQuoteSubstitutionEnabled = NO;
    f.automaticDashSubstitutionEnabled = NO;
    f.continuousSpellCheckingEnabled = NO;
    f.grammarCheckingEnabled = NO;
    f.verticallyResizable = YES;
    f.horizontallyResizable = NO;
    f.autoresizingMask = NSViewWidthSizable;
    f.textContainer.widthTracksTextView = YES;
    scroll.documentView = f;
    [self.window.contentView addSubview:scroll];
    return f;
}
- (void)record {
    if (!self.ready) return;
    BOOL active = NSApp.isActive, key = self.window.isKeyWindow;
    BOOL inA = self.window.firstResponder == self.a, inB = self.window.firstResponder == self.b;
    self.header.stringValue = [NSString stringWithFormat:@"Receiver B29    Active %d    Key %d    Focus %@",active,key,inA ? @"A" : inB ? @"B" : @"-"];
    self.aCounts.stringValue = [self.a summary:@"A"];
    self.bCounts.stringValue = [self.b summary:@"B"];
    self.aCounts.textColor = (key && inA) ? NSColor.systemGreenColor : NSColor.labelColor;
    self.bCounts.textColor = (key && inB) ? NSColor.systemGreenColor : NSColor.labelColor;
    // No field, clipboard or window string is ever interpolated. Labels
    // above contain only fixed counter names, numeric values and flags.
    int rc = fprintf(self.logFile, "seq=%lu reset=%lu markers=%lu links=%lu failures=%lu active=%d key=%d focusA=%d focusB=%d | %s | %s\n",
        (unsigned long)++self.sequence,(unsigned long)self.resets,
        (unsigned long)self.markers,(unsigned long)self.links,(unsigned long)self.failures,
        active,key,inA,inB,self.aCounts.stringValue.UTF8String,self.bCounts.stringValue.UTF8String);
    if (rc < 0 || fflush(self.logFile) != 0) {
        self.status.stringValue = @"LOG ERROR";
        self.status.textColor = NSColor.systemRedColor;
    }
}
- (void)focus:(Field *)field {
    [self.window makeFirstResponder:field];
    [self record];
}
- (void)focusA:(id)sender { [self focus:self.a]; }
- (void)focusB:(id)sender { [self focus:self.b]; }
- (void)reset:(id)sender {
    self.ready = NO;
    [self.a reset];
    [self.b reset];
    self.resets++;
    self.ready = YES;
    self.status.stringValue = @"Both cleared. Clipboard unchanged.";
    [self focus:self.current ?: self.a];
}
- (void)copySample:(NSString *)sample marker:(BOOL)marker {
    // The only write path. Called solely by an explicit sample button.
    NSPasteboard *board = NSPasteboard.generalPasteboard;
    [board clearContents];
    BOOL ok = [board setString:sample forType:NSPasteboardTypeString];
    if (ok && marker) self.markers++;
    else if (ok) self.links++;
    else self.failures++;
    self.status.stringValue = ok ? (marker ? @"Marker copied. Two spaces on each side." : @"URL copied. One tracking parameter.") : @"COPY FAILED";
    [self focus:self.current ?: self.a];
}
- (void)copyMarker:(id)sender { [self copySample:SyntheticMarker marker:YES]; }
- (void)copyLink:(id)sender { [self copySample:Link marker:NO]; }
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Receiver"];
    NSMenuItem *app = [menu addItemWithTitle:@"Receiver" action:nil keyEquivalent:@""];
    app.submenu = [[NSMenu alloc] initWithTitle:@"Receiver"];
    [app.submenu addItemWithTitle:@"Quit Receiver" action:@selector(terminate:) keyEquivalent:@"q"];
    NSMenuItem *edit = [menu addItemWithTitle:@"Edit" action:nil keyEquivalent:@""];
    edit.submenu = [[NSMenu alloc] initWithTitle:@"Edit"];
    [edit.submenu addItemWithTitle:@"Paste" action:@selector(paste:) keyEquivalent:@"v"];
    [edit.submenu addItemWithTitle:@"Select All" action:@selector(selectAll:) keyEquivalent:@"a"];
    NSApp.mainMenu = menu;
    NSRect frame = NSMakeRect(0,0,740,406);
    self.window = [[NSWindow alloc] initWithContentRect:frame styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable backing:NSBackingStoreBuffered defer:NO];
    self.window.releasedWhenClosed = NO;
    self.window.title = @"Receiver · Cliploom B29";
    self.window.contentView = [[View alloc] initWithFrame:frame];
    self.window.delegate = self;
    self.header = [self label:NSMakeRect(21,15,700,29) size:19 bold:YES];
    [self button:@"Copy marker" x:16 width:150 action:@selector(copyMarker:)];
    [self button:@"Copy URL" x:170 width:148 action:@selector(copyLink:)];
    [self button:@"Focus A" x:339 width:120 action:@selector(focusA:)];
    [self button:@"Focus B" x:463 width:120 action:@selector(focusB:)];
    [self button:@"Reset" x:604 width:120 action:@selector(reset:)];
    self.aCounts = [self label:NSMakeRect(21,101,700,25) size:15 bold:YES];
    self.a = [self editor:128];
    self.bCounts = [self label:NSMakeRect(21,226,700,25) size:15 bold:YES];
    self.b = [self editor:253];
    self.status = [self label:NSMakeRect(21,357,700,29) size:14 bold:NO];
    self.status.stringValue = @"Ready. Cmd+V via the normal Edit menu.";
    self.current = self.a;
    self.ready = YES;
    [self.window center];
    [self.window makeKeyAndOrderFront:nil];
    [NSApp activate];
    [self focus:self.a];
}
- (void)applicationDidBecomeActive:(NSNotification *)note { [self record]; }
- (void)applicationDidResignActive:(NSNotification *)note { [self record]; }
- (void)windowDidBecomeKey:(NSNotification *)note { [self record]; }
- (void)windowDidResignKey:(NSNotification *)note { [self record]; }
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)app { return YES; }
- (void)applicationWillTerminate:(NSNotification *)note { [self record]; }
@end

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        const char *flag = getenv("CLIPLOOM_DISPOSABLE_DESKTOP");
        struct passwd *account = getpwuid(getuid());
        if (argc != 2 || !flag || strcmp(flag,"1") || getuid()!=geteuid() ||
            !account || strcmp(account->pw_name,"labuser")) return 64;
        int fd = open(argv[1],O_WRONLY|O_APPEND|O_CREAT|O_NOFOLLOW|O_NONBLOCK|O_CLOEXEC,0600);
        struct stat st;
        if (fd<0 || fstat(fd,&st) || !S_ISREG(st.st_mode)) return 73;
        FILE *logFile = fdopen(fd,"a");
        if (!logFile) return 74;
        NSApplication *app = NSApplication.sharedApplication;
        // Launch Services already started the bundle as a regular app.
        // A redundant policy change can fail even with a usable window.
        if (app.activationPolicy != NSApplicationActivationPolicyRegular &&
            ![app setActivationPolicy:NSApplicationActivationPolicyRegular] &&
            app.activationPolicy != NSApplicationActivationPolicyRegular) return 75;
        Receiver *delegate = [Receiver new];
        delegate.logFile = logFile;
        app.delegate = delegate;
        [app run];
        [delegate record];
        fclose(logFile);
    }
    return 0;
}
