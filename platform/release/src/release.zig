//! kati-release — publication binary generator.
//!
//! Reads the target profiles, probes the toolchain of each target, builds the
//! ones that can be built here, and produces a publication set:
//!
//!   platform/binary/out/<target>/      the artifacts
//!   platform/binary/out/<target>.tar.gz  the archive
//!   platform/binary/out/manifest.json    the inventory with SHA-256 digests
//!   platform/binary/out/SHA256SUMS       the checksum list
//!
//! Policy: fail closed. A target whose toolchain is missing is recorded as
//! "not_built" with the reason; it is never presented as published. The
//! manifest records the digest of the scan report that gated the build, so a
//! published binary is traceable to the scan that cleared it.
//!
//! Usage:
//!   kati-release [--targets platform/targets] [--out platform/binary/out]
//!               [--only <id>] [--scan-report <file>] [--allow-missing]
//!
//! Exit codes: 0 all requested targets built, 1 at least one not built,
//! 2 generator error.

const std = @import("std");
const builtin = @import("builtin");
const profiles = @import("profiles");
const toolchain = @import("toolchain");
const manifest_lib = @import("manifest");
const archive = @import("archive");
const scanreport = @import("scanreport");

const Options = struct {
    targets_dir: []const u8 = "platform/targets",
    out_dir: []const u8 = "platform/binary/out",
    only: ?[]const u8 = null,
    scan_report: ?[]const u8 = null,
    manifest_path: ?[]const u8 = null,
    allow_missing: bool = false,
    version: []const u8 = "0.7.0",
};

fn usage() void {
    std.debug.print(
        \\kati-release — generador de binarios de publicacion
        \\
        \\  kati-release [--targets platform/targets] [--out platform/binary/out]
        \\                [--only <id>] [--scan-report <file>] [--allow-missing]
        \\                [--version <v>]
        \\
    , .{});
}

const EnvCtx = struct {
    map: *const std.process.Environ.Map,
    fn get(ctx: *const anyopaque, key: []const u8) ?[]const u8 {
        const self: *const EnvCtx = @ptrCast(@alignCast(ctx));
        return self.map.get(key);
    }
};

fn artifactKindName(kind: profiles.ArtifactKind) []const u8 {
    return switch (kind) {
        .static_lib => "static-lib",
        .shared_lib => "shared-lib",
        .exe => "exe",
        .wasm => "wasm",
    };
}

/// Replace every "{out}" placeholder with the target output directory.
fn expandTemplate(arena: std.mem.Allocator, template: []const u8, out_dir: []const u8) ![]const u8 {
    if (std.mem.indexOf(u8, template, "{out}") == null) return template;
    var list = std.array_list.Managed(u8).init(arena);
    var it = std.mem.splitSequence(u8, template, "{out}");
    var first = true;
    while (it.next()) |part| {
        if (!first) try list.appendSlice(out_dir);
        try list.appendSlice(part);
        first = false;
    }
    return list.toOwnedSlice();
}

fn runBuild(
    init: std.process.Init,
    arena: std.mem.Allocator,
    profile: profiles.Profile,
    out_dir: []const u8,
) !bool {
    if (profile.toolchain.build.len == 0) return false;

    var argv = std.array_list.Managed([]const u8).init(arena);
    for (profile.toolchain.build) |arg| {
        try argv.append(try expandTemplate(arena, arg, out_dir));
    }

    const cwd = profile.toolchain.cwd orelse ".";
    var child = try std.process.spawn(init.io, .{
        .argv = argv.items,
        .cwd = .{ .path = cwd },
        .stdout = .inherit,
        .stderr = .inherit,
    });
    const term = try child.wait(init.io);
    return term.success();
}

fn collectArtifact(
    arena: std.mem.Allocator,
    io: std.Io,
    out_dir: []const u8,
    artifact: profiles.Artifact,
) !?manifest_lib.Artifact {
    const full = try std.fs.path.join(arena, &.{ out_dir, artifact.path });
    const bytes = std.Io.Dir.cwd().readFileAlloc(io, full, arena, .limited(512 * 1024 * 1024)) catch return null;
    return manifest_lib.Artifact{
        .kind = artifactKindName(artifact.kind),
        .name = artifact.name,
        .path = artifact.path,
        .size = bytes.len,
        .sha256 = manifest_lib.sha256Hex(bytes),
    };
}

pub fn main(init: std.process.Init) !void {
    var it = std.process.Args.Iterator.init(init.minimal.args);
    _ = it.next();

    var opts = Options{};
    while (it.next()) |arg| {
        if (std.mem.eql(u8, arg, "--targets")) {
            opts.targets_dir = it.next() orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--out")) {
            opts.out_dir = it.next() orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--only")) {
            opts.only = it.next() orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--scan-report")) {
            opts.scan_report = it.next() orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--manifest")) {
            opts.manifest_path = it.next() orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--allow-missing")) {
            opts.allow_missing = true;
        } else if (std.mem.eql(u8, arg, "--version")) {
            opts.version = it.next() orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--help") or std.mem.eql(u8, arg, "-h")) {
            usage();
            return;
        } else {
            usage();
            return error.UnknownArgument;
        }
    }

    var arena_state = std.heap.ArenaAllocator.init(init.gpa);
    defer arena_state.deinit();
    const arena = arena_state.allocator();

    const list = try profiles.loadDir(arena, init.io, opts.targets_dir);

    const path_env = init.environ_map.get("PATH");
    const env_ctx = EnvCtx{ .map = init.environ_map };
    const env = toolchain.EnvLookup{ .ctx = &env_ctx, .getFn = EnvCtx.get };

    var scan_digest: ?[64]u8 = null;
    if (opts.scan_report) |p| {
        const bytes = std.Io.Dir.cwd().readFileAlloc(init.io, p, arena, .limited(64 * 1024 * 1024)) catch null;
        if (bytes) |b| {
            const report = try scanreport.parse(arena, b);
            scan_digest = manifest_lib.sha256Hex(b);
            var buf: [2048]u8 = undefined;
    var w = std.Io.File.stdout().writer(init.io, &buf);
            try w.interface.print("scan gate: {s} ({d} bloqueantes)\n", .{ p, report.blocking });
            try w.interface.flush();
            if (report.blocking > 0) return error.ScanGateFailed;
        }
    }

    std.Io.Dir.cwd().createDirPath(init.io, opts.out_dir) catch {};

    // The build command runs inside the profile working directory, so the
    // output prefix has to be absolute to land in the right place.
    var entries = std.array_list.Managed(manifest_lib.TargetEntry).init(arena);
    var built: usize = 0;
    var not_built: usize = 0;

    for (list) |profile| {
        if (opts.only) |only| {
            if (!std.mem.eql(u8, only, profile.id)) continue;
        }
        try profiles.validate(profile);

        const probe = try toolchain.detect(arena, init.io, profile, path_env, env);
        if (profile.toolchain.host_os) |host_os| {
            const current = @tagName(builtin.os.tag);
            if (!std.mem.eql(u8, host_os, current)) {
                not_built += 1;
                try entries.append(.{
                    .id = profile.id,
                    .triple = profile.triple,
                    .title = profile.title,
                    .status = "not_built",
                    .reason = try std.fmt.allocPrint(arena, "requiere host {s} (este host es {s})", .{ host_os, current }),
                    .toolchain = @tagName(profile.toolchain.kind),
                    .features = .{
                        .compression = profile.features.compression,
                        .mux = profile.features.mux,
                        .schema = profile.features.schema,
                        .big_endian = profile.features.big_endian,
                    },
                    .artifacts = &.{},
                });
                continue;
            }
        }
        if (!probe.available) {
            not_built += 1;
            try entries.append(.{
                .id = profile.id,
                .triple = profile.triple,
                .title = profile.title,
                .status = "not_built",
                .reason = probe.reason,
                .features = .{
                    .compression = profile.features.compression,
                    .mux = profile.features.mux,
                    .schema = profile.features.schema,
                    .big_endian = profile.features.big_endian,
                },
                .artifacts = &.{},
            });
            continue;
        }

        const target_out = try std.fs.path.join(arena, &.{ opts.out_dir, profile.id });
        std.Io.Dir.cwd().createDirPath(init.io, target_out) catch {};

        // The build prefix is resolved by the build system against its own
        // root, so it has to be relative to the working directory of the
        // build, not to the repository root. Both paths live inside the
        // repository, so the relative prefix is ".." per level of the working
        // directory plus the output path from the repository root.
        var depth: usize = 0;
        const cwd_rel = profile.toolchain.cwd orelse ".";
        if (!std.mem.eql(u8, cwd_rel, ".")) {
            var parts = std.mem.splitScalar(u8, cwd_rel, '/');
            while (parts.next()) |part| {
                if (part.len > 0) depth += 1;
            }
        }
        var prefix_buf = std.array_list.Managed(u8).init(arena);
        for (0..depth) |_| try prefix_buf.appendSlice("../");
        try prefix_buf.appendSlice(target_out);
        const prefix = prefix_buf.items;

        const ok = runBuild(init, arena, profile, prefix) catch false;
        if (!ok) {
            not_built += 1;
            try entries.append(.{
                .id = profile.id,
                .triple = profile.triple,
                .title = profile.title,
                .status = "not_built",
                .reason = "la construccion fallo (ver la salida del toolchain)",
                .toolchain = @tagName(profile.toolchain.kind),
                .toolchain_path = probe.path,
                .features = .{
                    .compression = profile.features.compression,
                    .mux = profile.features.mux,
                    .schema = profile.features.schema,
                    .big_endian = profile.features.big_endian,
                },
                .artifacts = &.{},
            });
            continue;
        }

        var arts = std.array_list.Managed(manifest_lib.Artifact).init(arena);
        var tar_entries = std.array_list.Managed(archive.Entry).init(arena);
        var missing = false;
        for (profile.artifacts) |artifact| {
            const collected = try collectArtifact(arena, init.io, target_out, artifact);
            if (collected == null) {
                missing = true;
                continue;
            }
            const art = collected.?;
            try arts.append(art);
            const full = try std.fs.path.join(arena, &.{ target_out, artifact.path });
            const bytes = try std.Io.Dir.cwd().readFileAlloc(init.io, full, arena, .limited(512 * 1024 * 1024));
            try tar_entries.append(.{ .name = artifact.path, .data = bytes });
        }

        if (missing) {
            not_built += 1;
            try entries.append(.{
                .id = profile.id,
                .triple = profile.triple,
                .title = profile.title,
                .status = "not_built",
                .reason = "la construccion termino pero faltan artefactos declarados",
                .toolchain = @tagName(profile.toolchain.kind),
                .toolchain_path = probe.path,
                .features = .{
                    .compression = profile.features.compression,
                    .mux = profile.features.mux,
                    .schema = profile.features.schema,
                    .big_endian = profile.features.big_endian,
                },
                .artifacts = &.{},
            });
            continue;
        }

        // SHA256SUMS inside the archive: one line per artifact.
        var sums = std.array_list.Managed(u8).init(arena);
        for (arts.items) |art| {
            const line = try std.fmt.allocPrint(arena, "{s}  {s}\n", .{ art.sha256, art.path });
            try sums.appendSlice(line);
        }
        try tar_entries.append(.{ .name = "SHA256SUMS", .data = sums.items });

        const archive_name = try std.fmt.allocPrint(arena, "{s}.tar.gz", .{profile.id});
        const archive_path = try std.fs.path.join(arena, &.{ opts.out_dir, archive_name });
        const archive_bytes = try archive.tarGz(arena, tar_entries.items);
        std.Io.Dir.cwd().writeFile(init.io, .{ .sub_path = archive_path, .data = archive_bytes }) catch return error.WriteFailed;

        built += 1;
        try entries.append(.{
            .id = profile.id,
            .triple = profile.triple,
            .title = profile.title,
            .status = "built",
            .toolchain = @tagName(profile.toolchain.kind),
            .toolchain_path = probe.path,
            .features = .{
                .compression = profile.features.compression,
                .mux = profile.features.mux,
                .schema = profile.features.schema,
                .big_endian = profile.features.big_endian,
            },
            .artifacts = arts.items,
            .archive = archive_name,
            .archive_sha256 = manifest_lib.sha256Hex(archive_bytes),
        });
    }

    const man = manifest_lib.Manifest{
        .product = "kati",
        .version = opts.version,
        .scan_report_sha256 = scan_digest,
        .targets = entries.items,
    };
    const json = try manifest_lib.toJson(man);
    const manifest_path = opts.manifest_path orelse try std.fs.path.join(arena, &.{ opts.out_dir, "manifest.json" });
    if (std.fs.path.dirname(manifest_path)) |parent| {
        std.Io.Dir.cwd().createDirPath(init.io, parent) catch {};
    }
    std.Io.Dir.cwd().writeFile(init.io, .{ .sub_path = manifest_path, .data = json }) catch return error.WriteFailed;

    // Top level SHA256SUMS: the manifest plus every archive.
    var sums = std.array_list.Managed(u8).init(arena);
    const manifest_line = try std.fmt.allocPrint(arena, "{s}  manifest.json\n", .{manifest_lib.sha256Hex(json)});
    try sums.appendSlice(manifest_line);
    for (entries.items) |e| {
        if (e.archive) |name| {
            if (e.archive_sha256) |d| {
                const line = try std.fmt.allocPrint(arena, "{s}  {s}\n", .{ d, name });
                try sums.appendSlice(line);
            }
        }
    }
    const sums_path = try std.fs.path.join(arena, &.{ opts.out_dir, "SHA256SUMS" });
    std.Io.Dir.cwd().writeFile(init.io, .{ .sub_path = sums_path, .data = sums.items }) catch return error.WriteFailed;

    var buf: [2048]u8 = undefined;
    var w = std.Io.File.stdout().writer(init.io, &buf);
    try w.interface.print("kati-release: {d} construidos, {d} no construidos\n", .{ built, not_built });
    for (entries.items) |e| {
        if (std.mem.eql(u8, e.status, "built")) {
            try w.interface.print("  built     {s} ({s})\n", .{ e.id, e.triple });
        } else {
            try w.interface.print("  not_built {s}: {s}\n", .{ e.id, e.reason orelse "sin motivo" });
        }
    }
    try w.interface.print("manifiesto: {s}\n", .{manifest_path});
    try w.interface.flush();

    if (not_built > 0 and !opts.allow_missing) return error.MissingTargets;
}
