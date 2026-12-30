//! Target profile model for the kati Build SDK.
//!
//! A profile is the single source of truth for one publication target:
//! triple, toolchain, artifacts, format features and packaging.
//! Profiles are plain JSON so a host editor can read them without a parser
//! dependency; the Zig side owns the schema and validates it.
//!
//! BIG O por frame: no aplica. Carga en cold path (una vez por target).
//! Complejidad: O(bytes del perfil) para parsear, O(n log n) para ordenar n perfiles.

const std = @import("std");

pub const Error = error{
    InvalidProfile,
    MissingField,
    SchemaMismatch,
    OutOfMemory,
};

pub const schema_id = "kati-target/1";

/// Compare two identifiers ignoring '-' and '_' separators.
fn eqNormalized(a: []const u8, b: []const u8) bool {
    var i: usize = 0;
    var j: usize = 0;
    while (i < a.len and j < b.len) {
        const ca = if (a[i] == '-') '_' else a[i];
        const cb = if (b[j] == '-') '_' else b[j];
        if (ca != cb) return false;
        i += 1;
        j += 1;
    }
    return i == a.len and j == b.len;
}

pub const ToolchainKind = enum {
    zig,
    clang,
    msvc,
    ndk,
    xcode,
    emscripten,
    console_sdk,

    /// Accepts both "console-sdk" and "console_sdk".
    pub fn parse(s: []const u8) ?ToolchainKind {
        const info = @typeInfo(ToolchainKind).@"enum";
        inline for (info.field_names, info.field_values) |name, value| {
            if (eqNormalized(name, s)) return @enumFromInt(value);
        }
        return null;
    }
};

pub const ArtifactKind = enum {
    static_lib,
    shared_lib,
    exe,
    wasm,

    /// Accepts both "static-lib" and "static_lib".
    pub fn parse(s: []const u8) ?ArtifactKind {
        const info = @typeInfo(ArtifactKind).@"enum";
        inline for (info.field_names, info.field_values) |name, value| {
            if (eqNormalized(name, s)) return @enumFromInt(value);
        }
        return null;
    }
};

pub const Artifact = struct {
    kind: ArtifactKind,
    name: []const u8,
    /// Path relative to the target output directory.
    path: []const u8,
};

pub const Toolchain = struct {
    kind: ToolchainKind,
    zig_target: ?[]const u8 = null,
    /// Executables looked up in PATH to decide whether the target is buildable.
    probe: []const []const u8 = &.{},
    min_version: ?[]const u8 = null,
    /// Environment variable that must point at a licensed SDK (console targets).
    sdk_env: ?[]const u8 = null,
    /// Working directory of the build command, relative to the repository root.
    cwd: ?[]const u8 = null,
    /// Host OS the build needs (for example "macos" for the Xcode targets).
    host_os: ?[]const u8 = null,
    /// Command template. "{out}" is replaced by the target output directory.
    build: []const []const u8 = &.{},
};

pub const Features = struct {
    compression: bool = true,
    mux: bool = true,
    schema: bool = true,
    big_endian: bool = false,
};

pub const Package = struct {
    archive: []const u8 = "tar.gz",
    strip: bool = true,
    layout: []const u8 = "prefix",
};

pub const Profile = struct {
    arena: std.mem.Allocator,
    schema: []const u8,
    id: []const u8,
    title: []const u8,
    triple: []const u8,
    os: []const u8,
    arch: []const u8,
    endianness: []const u8,
    family: []const u8,
    console: bool,
    toolchain: Toolchain,
    artifacts: []const Artifact,
    features: Features,
    package: Package,
    certification: ?[]const u8 = null,
    min_host_os: ?[]const u8 = null,
    notes: ?[]const u8 = null,
};

fn objField(v: std.json.Value, name: []const u8) Error!std.json.Value {
    switch (v) {
        .object => |o| return o.get(name) orelse error.MissingField,
        else => return error.InvalidProfile,
    }
}

fn reqString(v: std.json.Value, name: []const u8) Error![]const u8 {
    const f = try objField(v, name);
    return switch (f) {
        .string => |s| s,
        else => error.InvalidProfile,
    };
}

fn optField(v: std.json.Value, name: []const u8) std.json.Value {
    return switch (v) {
        .object => |o| o.get(name) orelse .null,
        else => .null,
    };
}

fn optString(v: std.json.Value, name: []const u8) Error!?[]const u8 {
    const f = optField(v, name);
    return switch (f) {
        .string => |s| s,
        .null => null,
        else => error.InvalidProfile,
    };
}

fn reqBool(v: std.json.Value, name: []const u8) Error!bool {
    const f = try objField(v, name);
    return switch (f) {
        .bool => |b| b,
        else => error.InvalidProfile,
    };
}

fn optBool(v: std.json.Value, name: []const u8, default: bool) Error!bool {
    const f = optField(v, name);
    return switch (f) {
        .bool => |b| b,
        .null => default,
        else => error.InvalidProfile,
    };
}

fn stringArray(arena: std.mem.Allocator, v: std.json.Value, name: []const u8) Error![]const []const u8 {
    const f = try objField(v, name);
    switch (f) {
        .null => return &.{},
        .array => |arr| {
            const out = try arena.alloc([]const u8, arr.items.len);
            for (arr.items, 0..) |item, i| {
                out[i] = switch (item) {
                    .string => |s| s,
                    else => return error.InvalidProfile,
                };
            }
            return out;
        },
        else => return error.InvalidProfile,
    }
}

pub fn parseValue(arena: std.mem.Allocator, v: std.json.Value) Error!Profile {
    const schema = try reqString(v, "schema");
    if (!std.mem.eql(u8, schema, schema_id)) return error.SchemaMismatch;

    const tc_v = try objField(v, "toolchain");
    const kind_s = try reqString(tc_v, "kind");
    const kind = ToolchainKind.parse(kind_s) orelse return error.InvalidProfile;

    const artifacts_v = try objField(v, "artifacts");
    var artifacts: []const Artifact = &.{};
    switch (artifacts_v) {
        .array => |arr| {
            const list = try arena.alloc(Artifact, arr.items.len);
            for (arr.items, 0..) |item, i| {
                const k_s = try reqString(item, "kind");
                list[i] = .{
                    .kind = ArtifactKind.parse(k_s) orelse return error.InvalidProfile,
                    .name = try reqString(item, "name"),
                    .path = try reqString(item, "path"),
                };
            }
            artifacts = list;
        },
        else => return error.InvalidProfile,
    }

    const feat_v = try objField(v, "features");
    const pack_v = try objField(v, "package");

    return .{
        .arena = arena,
        .schema = schema,
        .id = try reqString(v, "id"),
        .title = try reqString(v, "title"),
        .triple = try reqString(v, "triple"),
        .os = try reqString(v, "os"),
        .arch = try reqString(v, "arch"),
        .endianness = try reqString(v, "endianness"),
        .family = try reqString(v, "family"),
        .console = try reqBool(v, "console"),
        .toolchain = .{
            .kind = kind,
            .zig_target = try optString(tc_v, "zig_target"),
            .probe = try stringArray(arena, tc_v, "probe"),
            .min_version = try optString(tc_v, "min_version"),
            .sdk_env = try optString(tc_v, "sdk_env"),
            .cwd = try optString(tc_v, "cwd"),
            .host_os = try optString(tc_v, "host_os"),
            .build = try stringArray(arena, tc_v, "build"),
        },
        .artifacts = artifacts,
        .features = .{
            .compression = try optBool(feat_v, "compression", true),
            .mux = try optBool(feat_v, "mux", true),
            .schema = try optBool(feat_v, "schema", true),
            .big_endian = try optBool(feat_v, "big_endian", false),
        },
        .package = .{
            .archive = try reqString(pack_v, "archive"),
            .strip = try optBool(pack_v, "strip", true),
            .layout = try reqString(pack_v, "layout"),
        },
        .certification = try optString(v, "certification"),
        .min_host_os = try optString(v, "min_host_os"),
        .notes = try optString(v, "notes"),
    };
}

pub fn loadFromJson(arena: std.mem.Allocator, bytes: []const u8) Error!Profile {
    var parsed = std.json.parseFromSlice(std.json.Value, arena, bytes, .{}) catch return error.InvalidProfile;
    defer parsed.deinit();
    return parseValue(arena, parsed.value);
}

/// Load every *.json profile in a directory, sorted by id.
/// O(n log n) in the number of profiles.
pub fn loadDir(arena: std.mem.Allocator, io: std.Io, dir_path: []const u8) ![]Profile {
    var list = std.array_list.Managed(Profile).init(arena);
    // A directory can only be iterated when it was opened with iterate = true.
    var dir = try std.Io.Dir.cwd().openDir(io, dir_path, .{ .iterate = true });
    defer dir.close(io);
    var walker = try dir.walk(arena);
    while (try walker.next(io)) |entry| {
        if (entry.kind != .file) continue;
        if (!std.mem.endsWith(u8, entry.basename, ".json")) continue;
        const bytes = try dir.readFileAlloc(io, entry.path, arena, .limited(1024 * 1024));
        const profile = try loadFromJson(arena, bytes);
        try list.append(profile);
    }
    std.mem.sort(Profile, list.items, {}, struct {
        fn lessThan(_: void, a: Profile, b: Profile) bool {
            return std.mem.lessThan(u8, a.id, b.id);
        }
    }.lessThan);
    return list.toOwnedSlice();
}

/// Structural checks that the JSON schema cannot express.
pub fn validate(p: Profile) Error!void {
    if (p.id.len == 0) return error.InvalidProfile;
    if (!std.mem.eql(u8, p.endianness, "little")) return error.InvalidProfile;
    if (p.features.big_endian) return error.InvalidProfile;
    if (p.artifacts.len == 0) return error.InvalidProfile;
    if (p.toolchain.kind == .console_sdk and p.toolchain.sdk_env == null) return error.InvalidProfile;
    if (p.console and p.certification == null) return error.InvalidProfile;
    for (p.toolchain.probe) |probe| {
        if (probe.len == 0) return error.InvalidProfile;
    }
}

test "parse a minimal profile" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const bytes =
        \\{"schema":"kati-target/1","id":"x","title":"X","triple":"t","os":"linux","arch":"x86_64","endianness":"little","family":"desktop","console":false,"toolchain":{"kind":"zig","zig_target":null,"probe":["zig"],"min_version":null,"sdk_env":null,"build":[]},"artifacts":[],"features":{"compression":true,"mux":true,"schema":true,"big_endian":false},"package":{"archive":"tar.gz","strip":true,"layout":"prefix"}}
    ;
    const p = try loadFromJson(arena.allocator(), bytes);
    try std.testing.expectEqualStrings("x", p.id);
    try std.testing.expectEqual(ToolchainKind.zig, p.toolchain.kind);
    try std.testing.expectEqual(@as(usize, 1), p.toolchain.probe.len);
}
