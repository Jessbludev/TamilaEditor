/* abi_probe.c — checks the C ABI of the kati Build SDK from C.
 *
 * The Zig side is compiled into a static library and this program links
 * against it. It proves three things that a Zig only test cannot:
 *
 *   1. the header in platform/SDK/include/kati_build.h matches the exported
 *      functions and the layout of the structures;
 *   2. the ABI answers with the documented status codes, including the
 *      argument errors and the "not found" case;
 *   3. the fail closed policy holds from C: a target without a toolchain or
 *      without its licensed SDK is reported as unavailable, with a reason.
 *
 * Exit code 0 means every check passed.
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "kati_build.h"

static int failures = 0;

static void check(int condition, const char* what) {
    if (condition) {
        printf("ok   %s\n", what);
    } else {
        printf("FAIL %s\n", what);
        failures++;
    }
}

int main(void) {
    const char* dir = "platform/targets";

    int count = kati_build_target_count(dir);
    check(count > 0, "the catalog is not empty");
    printf("     targets=%d\n", count);

    kati_build_target_info info;
    memset(&info, 0, sizeof(info));
    int rc = kati_build_target_at(dir, 0, &info);
    check(rc == KATI_BUILD_OK, "the first target is returned");
    check(info.id[0] != '\0', "the target id is not empty");
    check(info.triple[0] != '\0', "the target triple is not empty");
    check(info.toolchain <= KATI_BUILD_TOOLCHAIN_CONSOLE_SDK, "the toolchain kind is known");
    printf("     id=%s triple=%s toolchain=%u\n", info.id, info.triple, info.toolchain);

    rc = kati_build_target_at(dir, count + 10, &info);
    check(rc == KATI_BUILD_NOT_FOUND, "an index outside the catalog is NOT_FOUND");

    rc = kati_build_target_at(dir, 0, NULL);
    check(rc == KATI_BUILD_INVALID_ARGUMENT, "a null output buffer is INVALID_ARGUMENT");

    rc = kati_build_target_count(NULL);
    check(rc == KATI_BUILD_INVALID_ARGUMENT, "a null directory is INVALID_ARGUMENT");

    /* The environment comes from the caller: the SDK never reads it. */
    const char* path_value = getenv("PATH");
    const char* keys[] = {"PATH"};
    const char* values[] = {path_value != NULL ? path_value : ""};
    kati_build_env env;
    env.keys = keys;
    env.values = values;
    env.count = 1;

    kati_build_probe_info probe;
    memset(&probe, 0, sizeof(probe));
    rc = kati_build_probe_target(dir, "linux-x64", &env, &probe);
    check(rc == KATI_BUILD_OK, "the probe answers for a known target");
    if (probe.available) {
        check(probe.path[0] != '\0', "an available toolchain has a path");
        printf("     path=%s\n", probe.path);
    } else {
        check(probe.reason[0] != '\0', "an unavailable toolchain has a reason");
        printf("     reason=%s\n", probe.reason);
    }

    memset(&probe, 0, sizeof(probe));
    rc = kati_build_probe_target(dir, "ps5", &env, &probe);
    check(rc == KATI_BUILD_OK, "the probe answers for a console target");
    check(!probe.available, "a console target without its licensed SDK is not available");
    check(probe.missing_sdk, "the missing licensed SDK is reported as such");
    check(strstr(probe.reason, "KATI_SDK_PS5") != NULL, "the reason names the variable");
    printf("     reason=%s\n", probe.reason);

    rc = kati_build_probe_target(dir, "no-such-target", &env, &probe);
    check(rc == KATI_BUILD_NOT_FOUND, "an unknown target is NOT_FOUND");

    if (failures > 0) {
        printf("%d check(s) failed\n", failures);
        return 1;
    }
    printf("all checks passed\n");
    return 0;
}
