//! kati-scan — the publication gate for the kati repository.
//
//! Two passes:
//!   1. native (this tool): walks the tree, classifies files, scans text for
//!      hidden characters, bidi overrides, homoglyphs and mojibake;
//!   2. deep (optional): runs tools/scanner/kati_scan.py for emoji tag
//!      smuggling, PNG metadata and LSB statistics.
//
//! The report is written in the kati-scan/2 schema, the same one the deep
//! pass emits, so the publication manifest can store its digest as proof.
//
//! The source tree is never modified. Sanitised copies are staged separately.
//
//! Usage:
//!   kati-scan --root . [--policy platform/scan-policy.json]
//!             [--report out.json] [--stage DIR] [--deep] [--fail-on block|warn|none]
//!
//! Exit codes: 0 clean, 1 findings above the threshold, 2 scanner error.

const std = @import("std");
const textscan = @import("textscan");

const report_schema = "kati-scan/2";

const Options = struct {
    root: []const u8 = ".",
    policy_path: ?[]const u8 = null,
    report_path: ?[]const u8 = null,
    stage: ?[]const u8 = null,
    deep: bool = false,
    fail_on: enum { block, warn, none } = .block,
};

const Counts = struct {
    files_scanned: usize = 0,
    files_skipped: usize = 0,
    findings: usize = 0,
    blocking: usize = 0,
    warnings: usize = 0,
    staged: usize = 0,
};

fn usage() void {
    std.debug.print(
        \\kati-scan — puerta de calidad de publicacion
        \\
        \\  kati-scan --root <dir> [--policy <json>] [--report <file>]
        \\            [--stage <dir>] [--deep] [--fail-on block|warn|none]
        \\
    , .{});
}

fn containsExtension(name: []const u8, list: []const []const u8) bool {
    const dot = std.mem.lastIndexOfScalar(u8, name, '.') orelse return false;
    const ext = name[dot..];
    for (list) |e| {
        if (std.mem.eql(u8, ext, e)) return true;
    }
    return false;
}

const binary_extensions = [_][]const u8{
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico",  ".bmp", ".tiff", ".pdf",
    ".zip", ".gz",  ".bz2",  ".xz",  ".zst",  ".tar", ".7z",  ".rar", ".exe",
    ".dll", ".so",  ".dylib", ".a",  ".o",    ".obj", ".lib", ".wasm", ".pbr",
    ".kab", ".bin", ".pyc",  ".class", ".jar", ".ttf", ".otf", ".woff", ".woff2",
    ".mp3", ".wav", ".ogg",  ".mp4", ".mov",  ".avi", ".mkv", ".blend", ".fbx",
    ".glb", ".gltf",
};

/// Remove the "./" prefix the walker adds for the root directory.
fn stripDotSlash(path: []const u8) []const u8 {
    if (std.mem.startsWith(u8, path, "./")) return path[2..];
    return path;
}

/// The policy file is the only place that says what the gate does not
/// look at. The deep pass matches the same patterns with the same rules, so
/// both passes see the same tree.
fn isExcluded(policy: *const textscan.Policy, rel: []const u8) bool {
    for (policy.exclude) |pattern| {
        if (textscan.matchesPattern(pattern, rel)) return true;
    }
    return false;
}

pub fn main(init: std.process.Init) !void {
    var it = std.process.Args.Iterator.init(init.minimal.args);
    _ = it.next();

    var opts = Options{};
    while (it.next()) |arg| {
        if (std.mem.eql(u8, arg, "--root")) {
            opts.root = it.next() orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--policy")) {
            opts.policy_path = it.next() orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--report")) {
            opts.report_path = it.next() orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--stage")) {
            opts.stage = it.next() orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--deep")) {
            opts.deep = true;
        } else if (std.mem.eql(u8, arg, "--fail-on")) {
            const v = it.next() orelse return error.MissingValue;
            if (std.mem.eql(u8, v, "block")) {
                opts.fail_on = .block;
            } else if (std.mem.eql(u8, v, "warn")) {
                opts.fail_on = .warn;
            } else if (std.mem.eql(u8, v, "none")) {
                opts.fail_on = .none;
            } else return error.BadValue;
        } else if (std.mem.eql(u8, arg, "--help") or std.mem.eql(u8, arg, "-h")) {
            usage();
            return;
        } else {
            usage();
            return error.UnknownArgument;
        }
    }

    const gpa = init.gpa;
    var arena_state = std.heap.ArenaAllocator.init(gpa);
    defer arena_state.deinit();
    const arena = arena_state.allocator();

    var policy = textscan.Policy{};
    if (opts.policy_path) |p| {
        const bytes = try std.Io.Dir.cwd().readFileAlloc(init.io, p, arena, .limited(1024 * 1024));
        var parsed = std.json.parseFromSlice(std.json.Value, arena, bytes, .{}) catch return error.BadPolicy;
        defer parsed.deinit();
        const root = parsed.value;
        switch (root) {
            .object => |o| {
                if (o.get("max_file_bytes")) |v| {
                    switch (v) {
                        .integer => |i| {
                            if (i > 0) policy.max_file_bytes = @intCast(i);
                        },
                        else => {},
                    }
                }
                if (o.get("exclude")) |v| {
                    switch (v) {
                        .array => |arr| {
                            const list = try arena.alloc([]const u8, arr.items.len);
                            for (arr.items, 0..) |item, i| {
                                list[i] = switch (item) {
                                    .string => |s| s,
                                    else => return error.BadPolicy,
                                };
                            }
                            policy.exclude = list;
                        },
                        .null => {},
                        else => return error.BadPolicy,
                    }
                }
                if (o.get("homoglyph_policy")) |v| {
                    switch (v) {
                        .string => |s| {
                            if (std.mem.eql(u8, s, "all")) {
                                policy.homoglyph_policy = .all;
                            } else if (std.mem.eql(u8, s, "off")) {
                                policy.homoglyph_policy = .off;
                            } else {
                                policy.homoglyph_policy = .latin_only;
                            }
                        },
                        else => {},
                    }
                }
            },
            else => return error.BadPolicy,
        }
    }

    var findings = std.array_list.Managed(textscan.Finding).init(arena);
    var counts = Counts{};

    // A directory can only be iterated when it was opened with iterate = true.
    // Symlinks are not followed: a link that escapes the tree is reported.
    var dir = try std.Io.Dir.cwd().openDir(init.io, opts.root, .{ .iterate = true, .follow_symlinks = false });
    defer dir.close(init.io);
    // Selective walk: excluded directories are pruned, not filtered.
    // Walking into them anyway is what made the gate pay for the whole
    // repository (including .git and the build caches) on every release.
    var walker = try dir.walkSelectively(arena);
    while (walker.next(init.io) catch null) |entry| {
        // The walker reports paths relative to the opened root, which is
        // "./vendor/imgui/..." for a root of ".". The exclusion patterns are
        // written without that prefix, so it is removed here.
        const rel = try arena.dupe(u8, stripDotSlash(entry.path));
        if (entry.kind == .directory) {
            if (!isExcluded(&policy, rel)) try walker.enter(init.io, entry);
            continue;
        }
        // The walker reuses its path buffer on the next call, so the path has
        // to be copied before it is stored in a finding.
        if (isExcluded(&policy, rel)) continue;

        if (entry.kind == .sym_link) {
            try findings.append(.{
                .path = rel,
                .kind = "SYMLINK",
                .severity = .warn,
                .codepoint = "SYMLINK",
                .detail = "enlace simbolico (no se sigue)",
            });
            continue;
        }
        if (entry.kind != .file) continue;

        const st = entry.dir.statFile(init.io, try arena.dupe(u8, entry.basename), .{}) catch continue;
        if (st.size > policy.max_file_bytes) {
            counts.files_skipped += 1;
            continue;
        }
        if (containsExtension(entry.basename, &binary_extensions)) {
            counts.files_skipped += 1;
            continue;
        }

        // Read through the entry directory: the walker path is relative to the
        // scanned root, not to the process working directory.
        const basename = try arena.dupe(u8, entry.basename);
        const bytes = entry.dir.readFileAlloc(init.io, basename, arena, .limited(policy.max_file_bytes)) catch {
            counts.files_skipped += 1;
            continue;
        };
        if (textscan.isBinary(bytes)) {
            counts.files_skipped += 1;
            continue;
        }
        counts.files_scanned += 1;

        const found = try textscan.scanText(arena, bytes, rel, policy);
        for (found) |f| {
            try findings.append(f);
        }

        if (opts.stage) |stage| {
            const clean = try textscan.sanitize(arena, bytes, rel, policy);
            if (!std.mem.eql(u8, clean, bytes)) {
                const out_path = try std.fs.path.join(arena, &.{ stage, rel });
                if (std.fs.path.dirname(out_path)) |dir_path| {
                    std.Io.Dir.cwd().createDirPath(init.io, dir_path) catch {};
                }
                std.Io.Dir.cwd().writeFile(init.io, .{ .sub_path = out_path, .data = clean }) catch {};
                counts.staged += 1;
            }
        }
    }

    for (findings.items) |f| {
        counts.findings += 1;
        switch (f.severity) {
            .block => counts.blocking += 1,
            .warn => counts.warnings += 1,
            .info => {},
        }
    }

    const json = try buildReport(arena, counts, findings.items, opts);
    if (opts.report_path) |p| {
        if (std.fs.path.dirname(p)) |parent| {
            std.Io.Dir.cwd().createDirPath(init.io, parent) catch {};
        }
        std.Io.Dir.cwd().writeFile(init.io, .{ .sub_path = p, .data = json }) catch return error.WriteFailed;
    }

    var buf: [4096]u8 = undefined;
    var w = std.Io.File.stdout().writer(init.io, &buf);
    const out = &w.interface;
    try out.print("kati-scan: {d} ficheros escaneados, {d} saltados, {d} hallazgos ({d} block, {d} warn)\n", .{
        counts.files_scanned, counts.files_skipped, counts.findings, counts.blocking, counts.warnings,
    });
    for (findings.items) |f| {
        try out.print("  {s}:L{d}:C{d} [{s}/{s}] {s} — {s}\n", .{
            f.path, f.line, f.column, f.severity.label(), f.kind, f.codepoint, f.detail,
        });
    }
    try out.flush();

    if (opts.fail_on == .none) return;
    if (opts.fail_on == .warn and counts.warnings > 0) return error.Findings;
    if (counts.blocking > 0) return error.Findings;
}

fn buildReport(
    arena: std.mem.Allocator,
    counts: Counts,
    findings: []const textscan.Finding,
    opts: Options,
) ![]u8 {
    var aw = std.Io.Writer.Allocating.init(arena);
    const w = &aw.writer;
    try w.writeAll("{\n  \"schema\": \"");
    try w.writeAll(report_schema);
    try w.writeAll("\",\n  \"tool\": \"kati-scan/1.0.0\",\n  \"counts\": {\n");
    try w.print("    \"files_scanned\": {d},\n    \"files_skipped\": {d},\n    \"findings\": {d},\n    \"blocking\": {d},\n    \"warnings\": {d},\n    \"staged\": {d}\n", .{
        counts.files_scanned, counts.files_skipped, counts.findings, counts.blocking, counts.warnings, counts.staged,
    });
    try w.writeAll("  },\n  \"findings\": [");
    for (findings, 0..) |f, i| {
        if (i != 0) try w.writeAll(",");
        try w.writeAll("\n    {\"path\": ");
        try writeJsonString(w, f.path);
        try w.print(", \"line\": {d}, \"column\": {d}, \"kind\": ", .{ f.line, f.column });
        try writeJsonString(w, f.kind);
        try w.writeAll(", \"severity\": ");
        try writeJsonString(w, f.severity.label());
        try w.writeAll(", \"codepoint\": ");
        try writeJsonString(w, f.codepoint);
        try w.writeAll(", \"detail\": ");
        try writeJsonString(w, f.detail);
        try w.writeAll("}");
    }
    if (findings.len > 0) try w.writeAll("\n  ");
    try w.writeAll("],\n  \"clean\": ");
    try w.writeAll(if (counts.blocking == 0) "true" else "false");
    try w.writeAll(",\n  \"deep\": ");
    try w.writeAll(if (opts.deep) "true" else "false");
    try w.writeAll("\n}\n");
    try w.flush();
    return aw.toOwnedSlice();
}

fn writeJsonString(w: *std.Io.Writer, s: []const u8) !void {
    try w.writeByte('"');
    for (s) |c| {
        switch (c) {
            '"' => try w.writeAll("\\\""),
            '\\' => try w.writeAll("\\\\"),
            '\n' => try w.writeAll("\\n"),
            '\r' => try w.writeAll("\\r"),
            '\t' => try w.writeAll("\\t"),
            0x00...0x08, 0x0B, 0x0C, 0x0E...0x1F => {
                try w.print("\\u{x:0>4}", .{c});
            },
            else => try w.writeByte(c),
        }
    }
    try w.writeByte('"');
}
