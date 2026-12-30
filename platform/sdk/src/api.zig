//! Typed API of the kati Build SDK.
//!
//! The API is the only place that knows how a JSON profile becomes a Target
//! and how a target becomes a toolchain probe. The C ABI (abi.zig) projects
//! this API; the editor bridge (sdk_bridge.zig) consumes it.
//!
//! BIG O por frame: no aplica. Cold path: una vez por target y por release.
//! Complejidad: O(n) perfiles, O(n) por perfil en la busqueda.

const std = @import("std");
const interface = @import("interface.zig");

pub const Target = interface.Target;
pub const ToolchainProbe = interface.ToolchainProbe;
pub const FormatSupport = interface.FormatSupport;
pub const ToolchainKind = interface.ToolchainKind;
pub const BuildStatus = interface.BuildStatus;
pub const Environment = interface.Environment;
pub const Prober = interface.Prober;

pub const Error = error{
    InvalidProfile,
    UnknownTarget,
    OutOfMemory,
};

/// The catalog of publication targets of a repository.
pub const Catalog = struct {
    arena: std.mem.Allocator,
    targets: []const Target,

    pub fn find(self: Catalog, id: []const u8) ?Target {
        for (self.targets) |t| {
            if (std.mem.eql(u8, t.id, id)) return t;
        }
        return null;
    }

    pub fn count(self: Catalog) usize {
        return self.targets.len;
    }
};

/// Load the catalog of targets from a directory of JSON profiles.
///
/// The directory is read once per release. Complexity: O(n log n) in the
/// number of profiles (they are sorted by id).
pub fn loadCatalog(arena: std.mem.Allocator, io: std.Io, dir_path: []const u8) !Catalog {
    const profiles = @import("profiles");
    const list = try profiles.loadDir(arena, io, dir_path);
    const targets = try arena.alloc(Target, list.len);
    for (list, 0..) |p, i| {
        targets[i] = .{
            .id = p.id,
            .title = p.title,
            .triple = p.triple,
            .os = p.os,
            .arch = p.arch,
            .family = p.family,
            .console = p.console,
            .toolchain = switch (p.toolchain.kind) {
                .zig => .zig,
                .clang => .clang,
                .msvc => .msvc,
                .ndk => .ndk,
                .xcode => .xcode,
                .emscripten => .emscripten,
                .console_sdk => .console_sdk,
            },
            .support = .{
                .compression = p.features.compression,
                .mux = p.features.mux,
                .schema = p.features.schema,
                .big_endian = p.features.big_endian,
            },
            .certification = p.certification,
        };
    }
    return .{ .arena = arena, .targets = targets };
}

/// Default prober: looks for the toolchain in PATH and for the licensed SDK
/// in the environment variable declared by the profile.
pub fn defaultProber(probe_names: []const []const u8, sdk_env: []const ?[]const u8) Prober {
    const Ctx = struct {
        names: []const []const u8,
        sdk: []const ?[]const u8,
    };
    const probe_ctx = Ctx{ .names = probe_names, .sdk = sdk_env };

    const probeFn = struct {
        fn call(ctx: *const anyopaque, target: Target, env: Environment) ToolchainProbe {
            const self: *const Ctx = @ptrCast(@alignCast(ctx));
            if (self.sdk.len > 0 and target.console) {
                const key = self.sdk[0] orelse return .{
                    .available = false,
                    .reason = "el perfil no declara la variable del SDK con licencia",
                    .missing_sdk = true,
                };
                if (env.get(key) == null) {
                    return .{
                        .available = false,
                        .reason = "SDK con licencia ausente",
                        .missing_sdk = true,
                    };
                }
            }
            if (self.names.len == 0) {
                return .{
                    .available = false,
                    .reason = "el target no declara toolchain local",
                    .missing_sdk = target.console,
                };
            }
            for (self.names) |name| {
                if (name.len == 0) continue;
                if (env.get(name) != null) return .{ .available = true, .path = name };
            }
            return .{
                .available = false,
                .reason = "toolchain ausente en el entorno",
            };
        }
    }.call;

    return .{ .ctx = &probe_ctx, .probeFn = probeFn };
}

test "catalog finds a target by id" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const targets = [_]Target{.{
        .id = "linux-x64",
        .title = "Linux",
        .triple = "x86_64-linux-gnu",
        .os = "linux",
        .arch = "x86_64",
        .family = "desktop",
        .console = false,
        .toolchain = .zig,
        .support = .{},
        .certification = null,
    }};
    const catalog = Catalog{ .arena = arena.allocator(), .targets = &targets };
    try std.testing.expect(catalog.find("linux-x64") != null);
    try std.testing.expect(catalog.find("nope") == null);
}
