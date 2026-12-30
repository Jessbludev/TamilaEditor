//! Toolchain detection for a target profile.
//!
//! Detection is filesystem-only: look for the probe executables in PATH and
//! check the licensed-SDK environment variable for console targets.
//! It never downloads anything and never executes the toolchain.
//!
//! BIG O por frame: no aplica. Cold path, una vez por target y por release.
//! Complejidad: O(P) donde P es el numero de entradas de PATH y de probes.

const std = @import("std");
const profiles = @import("profiles");

pub const EnvLookup = struct {
    ctx: *const anyopaque,
    getFn: *const fn (ctx: *const anyopaque, key: []const u8) ?[]const u8,

    pub fn get(self: EnvLookup, key: []const u8) ?[]const u8 {
        return self.getFn(self.ctx, key);
    }
};

pub const Probe = struct {
    /// True when the target can be built here.
    available: bool = false,
    /// Resolved path of the first probe binary found.
    path: ?[]const u8 = null,
    /// Human readable reason when the target is not buildable.
    reason: ?[]const u8 = null,
    /// Set when the target needs a licensed SDK that is not installed.
    missing_sdk: bool = false,
};

fn pathDirs(arena: std.mem.Allocator, path_env: ?[]const u8) ![][]const u8 {
    var list = std.array_list.Managed([]const u8).init(arena);
    const p = path_env orelse return list.toOwnedSlice();
    var it = std.mem.splitScalar(u8, p, ':');
    while (it.next()) |dir| {
        if (dir.len == 0) continue;
        try list.append(dir);
    }
    return list.toOwnedSlice();
}

/// Resolve an executable name against PATH. Returns null when not found.
pub fn findExecutable(arena: std.mem.Allocator, io: std.Io, name: []const u8, path_env: ?[]const u8) !?[]const u8 {
    if (std.mem.indexOfScalar(u8, name, '/') != null) {
        const st = std.Io.Dir.cwd().statFile(io, name, .{}) catch return null;
        if (st.kind != .file and st.kind != .sym_link) return null;
        return try arena.dupe(u8, name);
    }
    const dirs = try pathDirs(arena, path_env);
    for (dirs) |dir| {
        var buf: [std.fs.max_path_bytes]u8 = undefined;
        if (dir.len + 1 + name.len > buf.len) continue;
        const joined = try std.fmt.bufPrint(&buf, "{s}/{s}", .{ dir, name });
        const st = std.Io.Dir.cwd().statFile(io, joined, .{}) catch continue;
        if (st.kind != .file and st.kind != .sym_link) continue;
        return try arena.dupe(u8, joined);
    }
    return null;
}

/// Probe the toolchain required by a profile.
///
/// Policy: fail closed. A target with no toolchain is reported as
/// available = false with the reason; it is never silently "built".
pub fn detect(
    arena: std.mem.Allocator,
    io: std.Io,
    profile: profiles.Profile,
    path_env: ?[]const u8,
    env: EnvLookup,
) !Probe {
    if (profile.toolchain.sdk_env) |key| {
        if (env.get(key) == null) {
            return .{
                .available = false,
                .reason = try std.fmt.allocPrint(arena, "SDK con licencia ausente: la variable {s} no esta definida", .{key}),
                .missing_sdk = true,
            };
        }
    }
    if (profile.toolchain.probe.len == 0) {
        return .{
            .available = false,
            .reason = try std.fmt.allocPrint(arena, "el perfil {s} no declara toolchain local (SDK propietario bajo NDA)", .{profile.id}),
            .missing_sdk = profile.console,
        };
    }
    var found: ?[]const u8 = null;
    for (profile.toolchain.probe) |name| {
        const p = try findExecutable(arena, io, name, path_env);
        if (p) |hit| {
            found = hit;
            break;
        }
    }
    const hit = found orelse return .{
        .available = false,
        .reason = try std.fmt.allocPrint(arena, "toolchain ausente: {s}", .{profile.toolchain.probe[0]}),
    };
    return .{ .available = true, .path = hit };
}

test "path splitting ignores empty entries" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const dirs = try pathDirs(arena.allocator(), "/usr/bin::/bin");
    try std.testing.expectEqual(@as(usize, 2), dirs.len);
    try std.testing.expectEqualStrings("/usr/bin", dirs[0]);
    try std.testing.expectEqualStrings("/bin", dirs[1]);
}
