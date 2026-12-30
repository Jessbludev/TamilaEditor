//! Publication manifest: artifact inventory with SHA-256 digests.
//!
//! The manifest is the proof that a published binary came from a scanned tree:
//! it records the toolchain, the target triple, the digest of every artifact
//! and the digest of the scan report that gated the build.
//!
//! The JSON is written directly (not through the standard stringifier) so the
//! output stays byte stable and the key order is fixed.
//!
//! BIG O por frame: no aplica. Cold path (una vez por release).
//! Complejidad: O(total de bytes de los artefactos) para el hash.

const std = @import("std");
const jsonout = @import("jsonout.zig");

pub fn sha256Hex(bytes: []const u8) [64]u8 {
    var digest: [32]u8 = undefined;
    std.crypto.hash.sha2.Sha256.hash(bytes, &digest, .{});
    var out: [64]u8 = undefined;
    const hex = "0123456789abcdef";
    for (digest, 0..) |b, i| {
        out[i * 2] = hex[b >> 4];
        out[i * 2 + 1] = hex[b & 0x0f];
    }
    return out;
}

pub const Features = struct {
    compression: bool,
    mux: bool,
    schema: bool,
    big_endian: bool,
};

pub const Artifact = struct {
    kind: []const u8,
    name: []const u8,
    /// Path relative to the target output directory.
    path: []const u8,
    size: u64,
    sha256: [64]u8,
};

pub const TargetEntry = struct {
    id: []const u8,
    triple: []const u8,
    title: []const u8,
    /// "built" or "not_built". Never anything else.
    status: []const u8,
    reason: ?[]const u8 = null,
    toolchain: ?[]const u8 = null,
    toolchain_path: ?[]const u8 = null,
    features: Features,
    artifacts: []const Artifact,
    archive: ?[]const u8 = null,
    archive_sha256: ?[64]u8 = null,
};

pub const Manifest = struct {
    schema: []const u8 = "kati-manifest/1",
    product: []const u8,
    version: []const u8,
    format: []const u8 = "PBR",
    format_version: u8 = 1,
    license: []const u8 = "Apache-2.0",
    /// Digest of the scan report that gated this publication.
    scan_report_sha256: ?[64]u8 = null,
    targets: []const TargetEntry,
};

pub fn toJson(manifest: Manifest) ![]u8 {
    var aw = std.Io.Writer.Allocating.init(std.heap.page_allocator);
    errdefer aw.deinit();
    const w = &aw.writer;

    try w.writeAll("{\n");
    try w.writeAll("  ");
    try jsonout.field(w, "schema", manifest.schema);
    try w.writeAll(",\n  ");
    try jsonout.field(w, "product", manifest.product);
    try w.writeAll(",\n  ");
    try jsonout.field(w, "version", manifest.version);
    try w.writeAll(",\n  ");
    try jsonout.field(w, "format", manifest.format);
    try w.writeAll(",\n  ");
    try jsonout.fieldInt(w, "format_version", manifest.format_version);
    try w.writeAll(",\n  ");
    try jsonout.field(w, "license", manifest.license);
    if (manifest.scan_report_sha256) |d| {
        try w.writeAll(",\n  ");
        try jsonout.field(w, "scan_report_sha256", &d);
    }
    try w.writeAll(",\n  \"targets\": [");

    for (manifest.targets, 0..) |t, i| {
        if (i != 0) try w.writeAll(",");
        try w.writeAll("\n    {\n      ");
        try jsonout.field(w, "id", t.id);
        try w.writeAll(",\n      ");
        try jsonout.field(w, "title", t.title);
        try w.writeAll(",\n      ");
        try jsonout.field(w, "triple", t.triple);
        try w.writeAll(",\n      ");
        try jsonout.field(w, "status", t.status);
        if (t.reason) |r| {
            try w.writeAll(",\n      ");
            try jsonout.field(w, "reason", r);
        }
        if (t.toolchain) |tc| {
            try w.writeAll(",\n      ");
            try jsonout.field(w, "toolchain", tc);
        }
        if (t.toolchain_path) |tp| {
            try w.writeAll(",\n      ");
            try jsonout.field(w, "toolchain_path", tp);
        }
        try w.writeAll(",\n      \"features\": {");
        try jsonout.fieldBool(w, "compression", t.features.compression);
        try w.writeAll(", ");
        try jsonout.fieldBool(w, "mux", t.features.mux);
        try w.writeAll(", ");
        try jsonout.fieldBool(w, "schema", t.features.schema);
        try w.writeAll(", ");
        try jsonout.fieldBool(w, "big_endian", t.features.big_endian);
        try w.writeAll("},\n      \"artifacts\": [");
        for (t.artifacts, 0..) |art, j| {
            if (j != 0) try w.writeAll(",");
            try w.writeAll("\n        {");
            try jsonout.field(w, "kind", art.kind);
            try w.writeAll(", ");
            try jsonout.field(w, "name", art.name);
            try w.writeAll(", ");
            try jsonout.field(w, "path", art.path);
            try w.writeAll(", ");
            try jsonout.fieldInt(w, "size", art.size);
            try w.writeAll(", ");
            try jsonout.field(w, "sha256", &art.sha256);
            try w.writeAll("}");
        }
        if (t.artifacts.len > 0) try w.writeAll("\n      ");
        try w.writeAll("]");
        if (t.archive) |ar| {
            try w.writeAll(",\n      ");
            try jsonout.field(w, "archive", ar);
        }
        if (t.archive_sha256) |d| {
            try w.writeAll(",\n      ");
            try jsonout.field(w, "archive_sha256", &d);
        }
        try w.writeAll("\n    }");
    }
    if (manifest.targets.len > 0) try w.writeAll("\n  ");
    try w.writeAll("]\n}\n");
    try w.flush();
    return aw.toOwnedSlice();
}

test "sha256 of the empty input is the known constant" {
    const hex = sha256Hex("");
    try std.testing.expectEqualStrings(
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        &hex,
    );
}

test "manifest json carries the target status" {
    const man = Manifest{
        .product = "kati",
        .version = "0.7.0",
        .targets = &.{
            .{
                .id = "linux-x64",
                .triple = "x86_64-linux-gnu",
                .title = "Linux",
                .status = "built",
                .features = .{ .compression = true, .mux = true, .schema = true, .big_endian = false },
                .artifacts = &.{},
            },
        },
    };
    const json = try toJson(man);
    try std.testing.expect(std.mem.indexOf(u8, json, "\"status\": \"built\"") != null);
    try std.testing.expect(std.mem.indexOf(u8, json, "\"id\": \"linux-x64\"") != null);
}
