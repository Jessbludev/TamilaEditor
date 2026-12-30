//! C ABI of the kati Build SDK.
//!
//! The editor is written in Rust and the core in C++; neither calls Zig
//! internals. They call this ABI. The rules are the same ones the protocol
//! core follows:
//!
//!   * status codes, never exceptions;
//!   * the enum only grows: new codes are appended at the end;
//!   * the caller owns every buffer;
//!   * no global mutable state.
//!
//! The C header that mirrors this file is platform/SDK/include/kati_build.h.
//! The two are one contract: change them together.
//!
//! BIG O por frame: no aplica. La frontera se usa en cold path.

const std = @import("std");
const builtin = @import("builtin");
const interface = @import("interface.zig");
const api = @import("api.zig");
const profiles = @import("profiles");
const toolchain = @import("toolchain");

/// Stable status codes. Values 0..5 are frozen; new codes are appended.
pub const Status = enum(c_int) {
    ok = 0,
    invalid_argument = 1,
    not_found = 2,
    out_of_memory = 3,
    invalid_profile = 4,
    toolchain_missing = 5,
};

pub fn statusName(s: Status) [:0]const u8 {
    return switch (s) {
        .ok => "kati_build_ok",
        .invalid_argument => "kati_build_invalid_argument",
        .not_found => "kati_build_not_found",
        .out_of_memory => "kati_build_out_of_memory",
        .invalid_profile => "kati_build_invalid_profile",
        .toolchain_missing => "kati_build_toolchain_missing",
    };
}

/// The toolchain kinds, in the order of interface.ToolchainKind.
pub const ToolchainKind = enum(u8) {
    zig = 0,
    clang = 1,
    msvc = 2,
    ndk = 3,
    xcode = 4,
    emscripten = 5,
    console_sdk = 6,
};

fn toolchainKind(t: interface.ToolchainKind) ToolchainKind {
    return switch (t) {
        .zig => .zig,
        .clang => .clang,
        .msvc => .msvc,
        .ndk => .ndk,
        .xcode => .xcode,
        .emscripten => .emscripten,
        .console_sdk => .console_sdk,
    };
}

/// A target as seen from C. Plain data, no pointers into Zig internals.
/// Every string is NUL terminated; a longer string is truncated.
pub const TargetInfo = extern struct {
    id: [64]u8,
    title: [128]u8,
    triple: [64]u8,
    os: [32]u8,
    arch: [32]u8,
    family: [32]u8,
    /// Empty when the target has no certification checklist.
    certification: [64]u8,
    console: bool,
    toolchain: u8,
    support_compression: bool,
    support_mux: bool,
    support_schema: bool,
    support_big_endian: bool,
};

/// The result of probing the environment for a target's toolchain.
pub const ProbeInfo = extern struct {
    available: bool,
    missing_sdk: bool,
    /// Absolute path of the toolchain executable, empty when not found.
    path: [512]u8,
    /// Why the target cannot be built, empty when it can.
    reason: [256]u8,
};

/// The environment handed to the SDK by the caller.
///
/// The SDK never reads the process environment by itself: a host that embeds
/// it may have none, and reading it would tie the library to the operating
/// system. The caller passes what it knows. A null environment means "no
/// environment", and every target then fails closed.
pub const Env = extern struct {
    /// count NUL terminated keys.
    keys: [*c]const [*c]const u8,
    /// count NUL terminated values, parallel to keys.
    values: [*c]const [*c]const u8,
    count: usize,
};

/// Copy a slice into a fixed size C string buffer.
///
/// The buffer is always NUL terminated and the rest is zeroed, so a C
/// caller can strcmp it without knowing the length.
fn fillCStr(dst: []u8, src: []const u8) void {
    @memset(dst, 0);
    const n = @min(dst.len - 1, src.len);
    @memcpy(dst[0..n], src[0..n]);
}

/// The IO instance used by the ABI.
///
/// The C ABI has no Zig context, so it creates its own. It is single
/// threaded on purpose: the ABI is a cold path and must not install signal
/// handlers nor spawn worker threads inside the host editor.
fn makeIo() std.Io.Threaded {
    return std.Io.Threaded.init_single_threaded;
}

/// Look up a variable in the environment handed over by the caller.
const EnvCtx = struct {
    env: ?*const Env,

    fn lookup(self: *const EnvCtx, key: []const u8) ?[]const u8 {
        const e = self.env orelse return null;
        var i: usize = 0;
        while (i < e.count) : (i += 1) {
            if (std.mem.eql(u8, std.mem.span(e.keys[i]), key)) {
                return std.mem.span(e.values[i]);
            }
        }
        return null;
    }

    fn get(ctx: *const anyopaque, key: []const u8) ?[]const u8 {
        const self: *const EnvCtx = @ptrCast(@alignCast(ctx));
        return self.lookup(key);
    }
};

/// Number of targets in the catalog of the given directory.
pub export fn kati_build_target_count(dir_path: [*c]const u8) c_int {
    if (dir_path == null) return @intFromEnum(Status.invalid_argument);
    const path = dir_path;
    var arena_state = std.heap.ArenaAllocator.init(std.heap.page_allocator);
    defer arena_state.deinit();
    var threaded = makeIo();
    const catalog = api.loadCatalog(arena_state.allocator(), threaded.io(), std.mem.span(path)) catch {
        return @intFromEnum(Status.out_of_memory);
    };
    return @intCast(catalog.count());
}

/// Copy the target at index into the caller provided struct.
pub export fn kati_build_target_at(
    dir_path: [*c]const u8,
    index: c_int,
    out: ?*TargetInfo,
) c_int {
    if (dir_path == null) return @intFromEnum(Status.invalid_argument);
    const path = dir_path;
    const out_ptr = out orelse return @intFromEnum(Status.invalid_argument);
    var arena_state = std.heap.ArenaAllocator.init(std.heap.page_allocator);
    defer arena_state.deinit();
    var threaded = makeIo();
    const catalog = api.loadCatalog(arena_state.allocator(), threaded.io(), std.mem.span(path)) catch {
        return @intFromEnum(Status.out_of_memory);
    };
    if (index < 0 or @as(usize, @intCast(index)) >= catalog.count()) {
        return @intFromEnum(Status.not_found);
    }
    const t = catalog.targets[@intCast(index)];
    var info: TargetInfo = undefined;
    @memset(std.mem.asBytes(&info), 0);
    fillCStr(info.id[0..], t.id);
    fillCStr(info.title[0..], t.title);
    fillCStr(info.triple[0..], t.triple);
    fillCStr(info.os[0..], t.os);
    fillCStr(info.arch[0..], t.arch);
    fillCStr(info.family[0..], t.family);
    if (t.certification) |c| fillCStr(info.certification[0..], c);
    info.console = t.console;
    info.toolchain = @intFromEnum(toolchainKind(t.toolchain));
    info.support_compression = t.support.compression;
    info.support_mux = t.support.mux;
    info.support_schema = t.support.schema;
    info.support_big_endian = t.support.big_endian;
    out_ptr.* = info;
    return @intFromEnum(Status.ok);
}

/// Probe the toolchain of a target by id.
///
/// The environment comes from the caller. The probe fails closed: without a
/// toolchain, or without the licensed SDK the profile requires, the result
/// says so and gives the reason.
pub export fn kati_build_probe_target(
    dir_path: [*c]const u8,
    target_id: [*c]const u8,
    env: ?*const Env,
    out: ?*ProbeInfo,
) c_int {
    if (dir_path == null) return @intFromEnum(Status.invalid_argument);
    if (target_id == null) return @intFromEnum(Status.invalid_argument);
    const path = dir_path;
    const id = target_id;
    const out_ptr = out orelse return @intFromEnum(Status.invalid_argument);

    var arena_state = std.heap.ArenaAllocator.init(std.heap.page_allocator);
    defer arena_state.deinit();
    const arena = arena_state.allocator();
    var threaded = makeIo();
    const io = threaded.io();

    const list = profiles.loadDir(arena, io, std.mem.span(path)) catch {
        return @intFromEnum(Status.out_of_memory);
    };
    for (list) |p| {
        if (!std.mem.eql(u8, p.id, std.mem.span(id))) continue;
        profiles.validate(p) catch return @intFromEnum(Status.invalid_profile);

        var info: ProbeInfo = undefined;
        @memset(std.mem.asBytes(&info), 0);

        if (p.toolchain.host_os) |host_os| {
            const current = @tagName(builtin.os.tag);
            if (!std.mem.eql(u8, host_os, current)) {
                info.available = false;
                const reason = std.fmt.allocPrint(
                    arena,
                    "requiere host {s} (este host es {s})",
                    .{ host_os, current },
                ) catch return @intFromEnum(Status.out_of_memory);
                fillCStr(info.reason[0..], reason);
                out_ptr.* = info;
                return @intFromEnum(Status.ok);
            }
        }

        const env_ctx = EnvCtx{ .env = env };
        const lookup = toolchain.EnvLookup{ .ctx = &env_ctx, .getFn = EnvCtx.get };
        const probe = toolchain.detect(arena, io, p, env_ctx.lookup("PATH"), lookup) catch {
            return @intFromEnum(Status.out_of_memory);
        };
        info.available = probe.available;
        info.missing_sdk = probe.missing_sdk;
        if (probe.path) |probe_path| fillCStr(info.path[0..], probe_path);
        if (probe.reason) |reason| fillCStr(info.reason[0..], reason);
        out_ptr.* = info;
        return @intFromEnum(Status.ok);
    }
    return @intFromEnum(Status.not_found);
}

const demo_profile =
    \\{"schema":"kati-target/1","id":"demo","title":"Demo","triple":"x86_64-linux-gnu","os":"linux","arch":"x86_64","endianness":"little","family":"desktop","console":false,"toolchain":{"kind":"zig","probe":["kati-fake-toolchain"],"sdk_env":null,"build":[]},"artifacts":[{"kind":"static-lib","name":"kati","path":"lib/libkati.a"}],"features":{"compression":true,"mux":true,"schema":true,"big_endian":false},"package":{"archive":"tar.gz","strip":true,"layout":"prefix"}}
;

/// Write the demo profile into a temporary directory and return its path.
fn writeDemoProfile(tmp: *std.testing.TmpDir) ![:0]const u8 {
    try tmp.dir.writeFile(std.testing.io, .{ .sub_path = "demo.json", .data = demo_profile });
    const dir_path = try std.fs.path.join(std.testing.allocator, &.{ ".zig-cache", "tmp", tmp.sub_path[0..] });
    defer std.testing.allocator.free(dir_path);
    return std.testing.allocator.printSentinel("{s}", .{dir_path}, 0);
}

test "status codes are stable" {
    try std.testing.expectEqual(@as(c_int, 0), @intFromEnum(Status.ok));
    try std.testing.expectEqual(@as(c_int, 5), @intFromEnum(Status.toolchain_missing));
    try std.testing.expectEqualStrings("kati_build_ok", statusName(.ok));
}

test "the ABI reads the catalog of a directory" {
    var tmp = std.testing.tmpDir(.{});
    defer tmp.cleanup();
    const z = try writeDemoProfile(&tmp);
    defer std.testing.allocator.free(z);
    const zc: [*c]const u8 = @ptrCast(z.ptr);

    try std.testing.expectEqual(@as(c_int, 1), kati_build_target_count(zc));

    var info: TargetInfo = undefined;
    try std.testing.expectEqual(@as(c_int, 0), kati_build_target_at(zc, 0, &info));
    try std.testing.expectEqualStrings("demo", std.mem.sliceTo(&info.id, 0));
    try std.testing.expectEqualStrings("x86_64-linux-gnu", std.mem.sliceTo(&info.triple, 0));
    try std.testing.expectEqual(@as(u8, 0), info.toolchain);
    try std.testing.expect(info.support_compression);

    // An index outside the catalog is not found, not a crash.
    try std.testing.expectEqual(@as(c_int, 2), kati_build_target_at(zc, 7, &info));
    // A null buffer is an argument error, not a crash.
    try std.testing.expectEqual(@as(c_int, 1), kati_build_target_at(zc, 0, null));
    // A null path is an argument error too.
    try std.testing.expectEqual(@as(c_int, 1), kati_build_target_count(null));
}

test "the probe fails closed without a toolchain" {
    var tmp = std.testing.tmpDir(.{});
    defer tmp.cleanup();
    const z = try writeDemoProfile(&tmp);
    defer std.testing.allocator.free(z);
    const zc: [*c]const u8 = @ptrCast(z.ptr);

    // No environment: the toolchain cannot be found, and the reason is told.
    var probe: ProbeInfo = undefined;
    try std.testing.expectEqual(@as(c_int, 0), kati_build_probe_target(zc, "demo", null, &probe));
    try std.testing.expect(!probe.available);
    try std.testing.expect(probe.reason.len > 0);
    try std.testing.expect(std.mem.indexOf(u8, &probe.reason, "toolchain ausente") != null);

    // An environment whose PATH holds the toolchain makes the target buildable.
    try tmp.dir.writeFile(std.testing.io, .{ .sub_path = "kati-fake-toolchain", .data = "#!/bin/sh\n" });
    const path_value = try std.testing.allocator.printSentinel(
        ".zig-cache/tmp/{s}",
        .{tmp.sub_path},
        0,
    );
    defer std.testing.allocator.free(path_value);
    const key_value = try std.testing.allocator.printSentinel("PATH", .{}, 0);
    defer std.testing.allocator.free(key_value);
    const keys = [_][*c]const u8{@ptrCast(key_value.ptr)};
    const values = [_][*c]const u8{@ptrCast(path_value.ptr)};
    const env = Env{ .keys = &keys, .values = &values, .count = 1 };

    try std.testing.expectEqual(@as(c_int, 0), kati_build_probe_target(zc, "demo", &env, &probe));
    try std.testing.expect(probe.available);
    try std.testing.expect(std.mem.indexOf(u8, &probe.path, "kati-fake-toolchain") != null);

    // An unknown target is not found.
    try std.testing.expectEqual(@as(c_int, 2), kati_build_probe_target(zc, "nope", &env, &probe));
}
