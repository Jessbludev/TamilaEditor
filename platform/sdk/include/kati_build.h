/* kati_build.h — C ABI of the kati Build SDK.
 *
 * This header and platform/SDK/api/abi.zig are one contract: change them
 * together. The rules are the same ones the protocol core follows:
 *
 *   - status codes, never exceptions;
 *   - the enum only grows: new codes are appended at the end;
 *   - the caller owns every buffer;
 *   - no global mutable state.
 *
 * The SDK never reads the process environment by itself. The caller hands
 * over the environment it knows, so the library works the same in a host
 * that has none.
 */

#ifndef KATI_BUILD_H
#define KATI_BUILD_H

#include <stddef.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Stable status codes. Values 0..5 are frozen; new codes are appended. */
typedef enum {
    KATI_BUILD_OK = 0,
    KATI_BUILD_INVALID_ARGUMENT = 1,
    KATI_BUILD_NOT_FOUND = 2,
    KATI_BUILD_OUT_OF_MEMORY = 3,
    KATI_BUILD_INVALID_PROFILE = 4,
    KATI_BUILD_TOOLCHAIN_MISSING = 5
} kati_build_status;

/* The toolchain kinds, in the order of the Zig enum. */
typedef enum {
    KATI_BUILD_TOOLCHAIN_ZIG = 0,
    KATI_BUILD_TOOLCHAIN_CLANG = 1,
    KATI_BUILD_TOOLCHAIN_MSVC = 2,
    KATI_BUILD_TOOLCHAIN_NDK = 3,
    KATI_BUILD_TOOLCHAIN_XCODE = 4,
    KATI_BUILD_TOOLCHAIN_EMSCRIPTEN = 5,
    KATI_BUILD_TOOLCHAIN_CONSOLE_SDK = 6
} kati_build_toolchain_kind;

/* A target as seen from C. Every string is NUL terminated; a longer string
 * is truncated to the size of its buffer. */
typedef struct {
    char id[64];
    char title[128];
    char triple[64];
    char os[32];
    char arch[32];
    char family[32];
    /* Empty when the target has no certification checklist. */
    char certification[64];
    bool console;
    unsigned char toolchain; /* kati_build_toolchain_kind */
    bool support_compression;
    bool support_mux;
    bool support_schema;
    bool support_big_endian;
} kati_build_target_info;

/* The result of probing the environment for a target's toolchain. */
typedef struct {
    bool available;
    bool missing_sdk;
    /* Absolute path of the toolchain executable, empty when not found. */
    char path[512];
    /* Why the target cannot be built, empty when it can. */
    char reason[256];
} kati_build_probe_info;

/* The environment handed to the SDK by the caller. keys and values are
 * parallel arrays of count NUL terminated strings. */
typedef struct {
    const char* const* keys;
    const char* const* values;
    size_t count;
} kati_build_env;

/* Number of targets in the catalog of the given directory. */
int kati_build_target_count(const char* dir_path);

/* Copy the target at index into the caller provided struct. */
int kati_build_target_at(const char* dir_path, int index, kati_build_target_info* out);

/* Probe the toolchain of a target by id. The environment comes from the
 * caller; pass NULL to probe with no environment at all. */
int kati_build_probe_target(const char* dir_path, const char* target_id,
                             const kati_build_env* env, kati_build_probe_info* out);

#ifdef __cplusplus
}
#endif

#endif /* KATI_BUILD_H */
