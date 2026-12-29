#include <stdbool.h>

// 旧系统甚至没有 Swift 运行时。先在 C 层检查，再调用 Swift 桥。
bool sl_touch_sdk_ready(void) {
    if (__builtin_available(macOS 14.0, *)) return true;
    return false;
}
