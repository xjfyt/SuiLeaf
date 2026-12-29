#ifndef SUILEAF_BRIDGE_H
#define SUILEAF_BRIDGE_H

#ifdef __cplusplus
extern "C" {
#endif

#ifdef __OBJC__
#define SUILEAF_IN _Nonnull
#define SUILEAF_OUT _Nullable
#else
#define SUILEAF_IN
#define SUILEAF_OUT
#endif

/* All calls are synchronous. Use a serial background queue. The caller owns
 * the immutable, NUL-terminated UTF-8 input until the function returns.
 * Rust owns each returned JSON string. Check for NULL, copy the bytes, then
 * pass the original pointer to suileaf_free exactly once, even on errors. */
const char * SUILEAF_OUT suileaf_open(const char * SUILEAF_IN directory);
const char * SUILEAF_OUT suileaf_call(const char * SUILEAF_IN request_json);
void suileaf_free(const char * SUILEAF_IN response);

#undef SUILEAF_IN
#undef SUILEAF_OUT
#ifdef __cplusplus
}
#endif
#endif
