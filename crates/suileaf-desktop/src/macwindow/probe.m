// 独立 AppKit 离屏验收，使用与发行版本相同的桥接实现。build.rs 不链接此入口。
#import "window.m"
#include <assert.h>

// 统计桥接层的外观写入次数，重复绘制同一主题时不能触发下一轮主题更新。
@interface SLProbeWindow : NSWindow
@property NSUInteger appearanceWrites;
@end

@implementation SLProbeWindow
- (void)setAppearance:(NSAppearance *)appearance {
    ++_appearanceWrites;
    [super setAppearance:appearance];
}
@end

@interface SLProbeView : NSView
@property BOOL flippedCoordinates;
@end

@implementation SLProbeView
- (BOOL)isFlipped { return self.flippedCoordinates; }
- (BOOL)acceptsFirstResponder { return YES; }
@end

static void inspectTheme(SLProbeWindow *window, bool dark, bool automatic) {
    NSView *view = window.contentView;
    void *raw = (__bridge void *)view;
    bool system = sl_system_dark();
    sl_set_dark(raw, dark, automatic);
    NSUInteger written = window.appearanceWrites;
    for (int i = 0; i < 8; ++i) sl_set_dark(raw, dark, automatic);
    assert(window.appearanceWrites == written);
    assert(sl_system_dark() == system);
    if (@available(macOS 10.14, *)) {
        bool expected = automatic ? system : dark;
        assert((window.appearance == nil) == automatic);
        assert(sl_is_dark(window.effectiveAppearance) == expected);
        assert(sl_is_dark(view.effectiveAppearance) == expected);
        for (NSView *backdrop in view.subviews) {
            assert(sl_is_dark(backdrop.effectiveAppearance) == expected);
            for (NSView *child in backdrop.subviews) {
                assert(sl_is_dark(child.effectiveAppearance) == expected);
            }
        }
    }
}

// 在独立测试进程内改变应用外观，模拟系统变化。不得修改设备全局外观设置。
static void inspectSystemChange(SLProbeWindow *window) {
    if (@available(macOS 10.14, *)) {
        NSAppearance *original = NSApp.appearance;
        @try {
            inspectTheme(window, false, true);
            NSUInteger before = window.appearanceWrites;
            NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
            assert(sl_system_dark());
            inspectTheme(window, false, true);
            NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
            assert(!sl_system_dark());
            inspectTheme(window, false, true);
            assert(before == window.appearanceWrites);
        } @finally {
            NSApp.appearance = original;
        }
    }
}

static void inspect(SLProbeWindow *window, CALayer *canvas) {
    NSView *view = window.contentView;
    void *raw = (__bridge void *)view;
    NSView *root = view;
    while (root.superview) root = root.superview;
    [root layoutSubtreeIfNeeded];
    NSRect bounds = view.bounds;
    assert(!window.visible);
    assert(window.firstResponder == view);
    assert(!sl_fullscreen(raw));
    if (@available(macOS 11.0, *)) {
        NSToolbar *bar = window.toolbar;
        assert(bar && window.toolbarStyle == NSWindowToolbarStyleUnifiedCompact);
        NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
        [center postNotificationName:NSWindowWillEnterFullScreenNotification object:window];
        assert(!window.toolbar);
        [center postNotificationName:NSWindowDidExitFullScreenNotification object:window];
        assert(window.toolbar == bar && window.toolbarStyle == NSWindowToolbarStyleUnifiedCompact);
        [root layoutSubtreeIfNeeded];
    }
    for (NSUInteger i = 0; i < 3; ++i) {
        NSButton *button = [window standardWindowButton:i];
        assert(button);
        NSRect r = [view convertRect:button.bounds fromView:button];
        NSPoint p = NSMakePoint(NSMidX(r), NSMidY(r));
        BOOL rtl = window.windowTitlebarLayoutDirection == NSUserInterfaceLayoutDirectionRightToLeft;
        assert((rtl ? NSWidth(bounds) - p.x : p.x) < 100);
        assert((view.isFlipped ? p.y : NSHeight(bounds) - p.y) < 30);
        assert([root hitTest:[root convertPoint:p fromView:view]] == button);
    }
    // 离屏验证不会派发用户输入，缺少当前左键事件时不能触发拖动。
    assert(!sl_titlebar_press(raw));
    bool enabled = false;
    if (@available(macOS 10.14, *)) {
        enabled = !sl_reduced_transparency() && !sl_increased_contrast();
    }
    inspectTheme(window, true, false);
    assert(sl_sidebar(raw, 8, 8, 220, NSHeight(bounds) - 26, 24) == enabled);
    NSView *original = view.subviews.firstObject;
    inspectTheme(window, true, false);
    inspectTheme(window, false, false);
    inspectTheme(window, true, false);
    inspectTheme(window, false, true);
    inspectSystemChange(window);
    assert(original == view.subviews.firstObject);
    if (enabled) {
        assert(view.subviews.count == 1);
        SLBackdrop *backdrop = (SLBackdrop *)view.subviews.firstObject;
        assert([backdrop isKindOfClass:SLBackdrop.class]);
        assert(backdrop.layer.zPosition < canvas.zPosition);
        assert([backdrop hitTest:NSMakePoint(24, 380)] == nil);
        assert(NSMinY(backdrop.frame) == (view.isFlipped ? 8 : 18));
        assert(sl_sidebar(raw, 7, 7, 206, NSHeight(bounds) - 14, 23));
        assert(view.subviews.count == 1 && view.subviews.firstObject == backdrop);
        assert(NSWidth(backdrop.frame) == 206 && backdrop.layer.cornerRadius == 23);
#if __has_include(<AppKit/NSGlassEffectView.h>)
        if (@available(macOS 26.0, *)) {
            NSGlassEffectView *glass = nil;
            for (NSView *child in backdrop.subviews) {
                if ([child isKindOfClass:NSGlassEffectView.class]) glass = (NSGlassEffectView *)child;
            }
            assert(glass && glass.contentView && glass.cornerRadius == 23);
            assert(NSEqualSizes(glass.bounds.size, backdrop.bounds.size));
        }
#endif
        for (unsigned x = 100; x < NSWidth(bounds) - 100; x += 4) {
            for (unsigned y = 6; y < NSHeight(bounds) - 18; y += 5) {
                NSPoint p = [root convertPoint:NSMakePoint(x + 0.5, y + 0.5) fromView:view];
                assert([root hitTest:p] == view);
            }
        }
        // 保护 CPUI 画布。出现意外层级顺序时，必须移除底衬而非仅改变背景色。
        backdrop.layer.zPosition = 2;
        assert(!sl_sidebar(raw, 7, 7, 206, NSHeight(bounds) - 14, 23));
        assert(view.subviews.count == 0);
    }
    assert(!sl_sidebar(raw, NAN, 8, 220, 620, 20));
    assert(!sl_sidebar(raw, 8, 8, NSWidth(bounds), 20, 10));
    assert(sl_sidebar(raw, 7, 7, 206, NSHeight(bounds) - 14, 23) == enabled);
    assert(!sl_sidebar(raw, 0, 0, 0, 0, 0));
    assert(view.subviews.count == 0);
    assert(canvas.superlayer == view.layer && !window.visible);
    assert(window.firstResponder == view);
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        for (int flip = 0; flip <= 1; ++flip) {
            NSWindowStyleMask mask = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable | NSWindowStyleMaskFullSizeContentView;
            SLProbeWindow *window = [[SLProbeWindow alloc] initWithContentRect:NSMakeRect(0, 0, 1190, 790)
                                                          styleMask:mask backing:NSBackingStoreBuffered defer:NO];
            window.releasedWhenClosed = NO;
            SLProbeView *view = [[SLProbeView alloc] initWithFrame:window.contentView.bounds];
            view.flippedCoordinates = flip;
            window.contentView = view;
            window.titlebarAppearsTransparent = YES;
            window.titleVisibility = NSWindowTitleHidden;
            view.wantsLayer = YES;
            CALayer *canvas = CALayer.layer;
            canvas.zPosition = 1;
            [view.layer addSublayer:canvas];
            assert([window makeFirstResponder:view]);
            sl_install((__bridge void *)view);
            sl_install((__bridge void *)view);
            inspect(window, canvas);
            [window setContentSize:NSMakeSize(980, 680)];
            inspect(window, canvas);
            [window setContentSize:NSMakeSize(1680, 1000)];
            inspect(window, canvas);
            [window close];
        }
        puts("AppKit window checks passed (6 layouts, dark/light/system)");
    }
}
