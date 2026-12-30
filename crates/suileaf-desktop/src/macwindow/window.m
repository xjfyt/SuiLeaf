// AppKit 只持有系统材质。正文、命中和选区均留在原始的 winit 视图上。
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>
#include <stdbool.h>
#include <math.h>

// 不替换 NSWindow.contentView 或代理。透明底衬包含的任何子视图都不参与命中。
@interface SLBackdrop : NSVisualEffectView
- (void)roundToRadius:(CGFloat)radius;
@end

@implementation SLBackdrop
- (NSView *)hitTest:(NSPoint)point {
    (void)point;
    return nil;
}

- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self == nil) return nil;

    self.wantsLayer = YES;
    // 不覆盖窗口外观，已有底衬与重新挂载的底衬均跟随所属窗口。
    self.material = NSVisualEffectMaterialSidebar;
    self.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    self.state = NSVisualEffectStateFollowsWindowActiveState;
    self.accessibilityElement = NO;
    self.accessibilityChildren = @[];

#if __has_include(<AppKit/NSGlassEffectView.h>)
    if (@available(macOS 26.0, *)) {
        NSGlassEffectView *glass = [[NSGlassEffectView alloc] initWithFrame:self.bounds];
        glass.style = NSGlassEffectViewStyleRegular;
        glass.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        // 玻璃在自己的 contentView 内建立效果，不能把 winit 的宿主视图移进来。
        glass.contentView = [[NSView alloc] initWithFrame:glass.bounds];
        [self addSubview:glass];
    }
#endif
    return self;
}

- (void)roundToRadius:(CGFloat)radius {
    if (self.layer.cornerRadius == radius) return;
    self.layer.cornerRadius = radius;
    self.layer.masksToBounds = YES;
#if __has_include(<AppKit/NSGlassEffectView.h>)
    if (@available(macOS 26.0, *)) {
        for (NSView *subview in self.subviews) {
            if ([subview isKindOfClass:NSGlassEffectView.class]) {
                ((NSGlassEffectView *)subview).cornerRadius = radius;
            }
        }
    }
#endif
}
@end

bool sl_reduced_motion(void) {
    @try {
        return !NSThread.isMainThread || NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    } @catch (NSException *exception) {
        return true;
    }
}

bool sl_reduced_transparency(void) {
    @try {
        return !NSThread.isMainThread || NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceTransparency;
    } @catch (NSException *exception) {
        return true;
    }
}

bool sl_increased_contrast(void) {
    @try {
        return !NSThread.isMainThread || NSWorkspace.sharedWorkspace.accessibilityDisplayShouldIncreaseContrast;
    } @catch (NSException *exception) {
        return true;
    }
}

// 空的原生工具栏只负责普通窗口的红绿灯位置。进入全屏前必须拆下它，
// 否则 AppKit 会为其另建一个跨越整个屏幕的空白工具栏，挡住画布和命中区。
@interface SLCompactToolbar : NSToolbar
- (void)enter:(NSNotification *)event;
- (void)exit:(NSNotification *)event;
@end

@implementation SLCompactToolbar
- (void)enter:(NSNotification *)event {
    NSWindow *window = event.object;
    if (window.toolbar == self) window.toolbar = nil;
}
- (void)exit:(NSNotification *)event {
    NSWindow *window = event.object;
    if (!window.toolbar) window.toolbar = self;
    [window.contentView setNeedsDisplay:YES];
}
@end

static char sl_toolbar_key;

bool sl_fullscreen(void *raw) {
    if (!raw || !NSThread.isMainThread) return false;
    @try {
        NSWindow *window = [(__bridge NSView *)raw window];
        return (window.styleMask & NSWindowStyleMaskFullScreen) != 0;
    } @catch (NSException *exception) {
        return false;
    }
}

void sl_install(void *raw) {
    if (!raw || !NSThread.isMainThread) return;
    @try {
        NSWindow *window = [(__bridge NSView *)raw window];
        if (!window) return;
        window.tabbingMode = NSWindowTabbingModeDisallowed;
        if (@available(macOS 11.0, *)) {
            // 交给系统布置原生按钮、圆角和全屏过渡。透明空工具栏其余位置允许点到 CPUI。
            window.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
            window.toolbarStyle = NSWindowToolbarStyleUnifiedCompact;
            if (!window.toolbar && !objc_getAssociatedObject(window, &sl_toolbar_key)) {
                SLCompactToolbar *bar = [[SLCompactToolbar alloc] initWithIdentifier:@"SuiLeafUnifiedTitlebar"];
                bar.displayMode = NSToolbarDisplayModeIconOnly;
                bar.allowsUserCustomization = NO;
                // 全屏期间由所属窗口持有，不替换 winit 的窗口代理，不与别的窗口共享状态。
                objc_setAssociatedObject(window, &sl_toolbar_key, bar, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
                NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
                [center addObserver:bar selector:@selector(enter:) name:NSWindowWillEnterFullScreenNotification object:window];
                [center addObserver:bar selector:@selector(exit:) name:NSWindowDidExitFullScreenNotification object:window];
                if (!sl_fullscreen(raw)) window.toolbar = bar;
            }
        }
    } @catch (NSException *exception) {
        // 系统未提供可用工具栏时，保留 winit 的窗口按钮和默认尺寸。
    }
}

static bool sl_is_dark(NSAppearance *appearance) {
    if (@available(macOS 10.14, *)) {
        NSAppearanceName match = [appearance bestMatchFromAppearancesWithNames:
            @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]];
        return [match isEqualToString:NSAppearanceNameDarkAqua];
    }
    return false;
}

bool sl_system_dark(void) {
    if (!NSThread.isMainThread) return false;
    @try {
        // 只覆盖窗口外观，应用外观始终继承自系统。
        return sl_is_dark(NSApp.effectiveAppearance);
    } @catch (NSException *exception) {
        return false;
    }
}

// winit 只在窗口未指定外观时派发 ThemeChanged。不要在绘制循环中重复写入 appearance。
void sl_set_dark(void *raw, bool dark, bool followSystem) {
    if (!raw || !NSThread.isMainThread) return;
    @try {
        NSWindow *window = [(__bridge NSView *)raw window];
        if (!window) return;
        if (followSystem) {
            if (window.appearance) window.appearance = nil;
            return;
        }
        if (@available(macOS 10.14, *)) {
            NSAppearanceName name = dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua;
            if ([window.appearance.name isEqualToString:name]) return;
            NSAppearance *appearance = [NSAppearance appearanceNamed:name];
            if (appearance) window.appearance = appearance;
        }
    } @catch (NSException *exception) {
        // 保留上次有效的原生外观，不将 AppKit 异常带入 Rust。
    }
}

static bool sl_material_enabled(void) {
    // 不支持 Dark Aqua 的旧系统回退到 CPUI 自绘底色，保证两种主题均能读清文字。
    if (@available(macOS 10.14, *)) {
        return !sl_reduced_transparency() && !sl_increased_contrast();
    }
    return false;
}

bool sl_sidebar(void *raw, double x, double y, double width, double height, double radius) {
    if (!raw || !NSThread.isMainThread) return false;
    @try {
        NSView *view = (__bridge NSView *)raw;
        SLBackdrop *backdrop = nil;
        for (NSView *subview in view.subviews) {
            if ([subview isKindOfClass:SLBackdrop.class]) {
                backdrop = (SLBackdrop *)subview;
                break;
            }
        }
        NSRect b = view.bounds;
        if (!view.window || !view.layer || !isfinite(x + y + width + height + radius)
            || x < 0 || y < 0 || width <= 0 || height <= 0 || radius < 0
            || x + width > NSWidth(b) || y + height > NSHeight(b)
            || !sl_material_enabled()) {
            [backdrop removeFromSuperview];
            return false;
        }
        NSRect frame = NSMakeRect(NSMinX(b) + x,
            view.isFlipped ? NSMinY(b) + y : NSMaxY(b) - y - height, width, height);
        if (!backdrop) {
            backdrop = [[SLBackdrop alloc] initWithFrame:frame];
            if (!backdrop) return false;
            // plinth-render 的呈现层 zPosition 为 1，材质在其下方。原生视图生命周期随宿主。
            [view addSubview:backdrop positioned:NSWindowBelow relativeTo:nil];
        } else if (!NSEqualRects(backdrop.frame, frame)) {
            backdrop.frame = frame;
        }
        [backdrop roundToRadius:MIN(radius, MIN(width, height) * 0.5)];
        if (!backdrop.layer || backdrop.layer.zPosition >= 1 || backdrop.hidden) {
            [backdrop removeFromSuperview];
            return false;
        }
        return true;
    } @catch (NSException *exception) {
        // 失败时上层保持 CPUI 全不透明，始终有正常可用的侧栏。
        return false;
    }
}

bool sl_titlebar_press(void *raw) {
    if (!raw || !NSThread.isMainThread) return false;
    @try {
        NSWindow *window = [(__bridge NSView *)raw window];
        NSEvent *event = NSApp.currentEvent;
        if (!window || event.window != window || event.type != NSEventTypeLeftMouseDown
            || window.attachedSheet || (window.styleMask & NSWindowStyleMaskFullScreen)) {
            return false;
        }
        if (event.clickCount == 2) {
            NSString *action = [NSUserDefaults.standardUserDefaults stringForKey:@"AppleActionOnDoubleClick"];
            if (![action isEqualToString:@"None"]) {
                SEL selector = [action isEqualToString:@"Minimize"] ? @selector(performMiniaturize:)
                                                                    : @selector(performZoom:);
                // 等 winit 当前事件派发结束再执行系统缩放动画。
                [window performSelector:selector withObject:nil afterDelay:0];
            }
        } else {
            [window performWindowDragWithEvent:event];
        }
        return true;
    } @catch (NSException *exception) {
        return false;
    }
}
