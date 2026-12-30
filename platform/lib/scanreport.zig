//! Reader for the scan report produced by tools/scanner/kati_scan.py.
//!
//! The report is the gate evidence: the publication manifest stores its digest,
//! so a published binary can be traced back to the exact scan that cleared it.
//!
//! BIG O por frame: no aplica. Cold path (una vez por release).
//! Complejidad: O(bytes del informe) para parsear, O(f) para recorrer hallazgos.

const std = @import("std");

pub const schema_id = "kati-scan/2";

pub const Finding = struct {
    path: []const u8,
    line: usize = 0,
    column: usize = 0,
    kind: []const u8 = "",
    severity: []const u8 = "warn",
    codepoint: []const u8 = "",
    detail: []const u8 = "",
};

pub const Report = struct {
    arena: std.mem.Allocator,
    schema: []const u8,
    files_scanned: usize = 0,
    files_skipped: usize = 0,
    findings: []const Finding,
    /// Findings whose severity is "block".
    blocking: usize = 0,
};

fn get(v: std.json.Value, name: []const u8) ?std.json.Value {
    switch (v) {
        .object => |o| return o.get(name),
        else => return null,
    }
}

fn getStr(v: std.json.Value, name: []const u8) []const u8 {
    const f = get(v, name) orelse return "";
    return switch (f) {
        .string => |s| s,
        else => "",
    };
}

fn getInt(v: std.json.Value, name: []const u8) usize {
    const f = get(v, name) orelse return 0;
    return switch (f) {
        .integer => |i| if (i < 0) 0 else @intCast(i),
        else => 0,
    };
}

pub fn parse(arena: std.mem.Allocator, bytes: []const u8) !Report {
    var parsed = std.json.parseFromSlice(std.json.Value, arena, bytes, .{}) catch return error.InvalidReport;
    defer parsed.deinit();
    const root = parsed.value;

    const schema = getStr(root, "schema");
    if (!std.mem.eql(u8, schema, schema_id)) return error.SchemaMismatch;

    var findings: []const Finding = &.{};
    if (get(root, "findings")) |f| {
        switch (f) {
            .array => |arr| {
                const list = try arena.alloc(Finding, arr.items.len);
                for (arr.items, 0..) |item, i| {
                    list[i] = .{
                        .path = getStr(item, "path"),
                        .line = getInt(item, "line"),
                        .column = getInt(item, "column"),
                        .kind = getStr(item, "kind"),
                        .severity = getStr(item, "severity"),
                        .codepoint = getStr(item, "codepoint"),
                        .detail = getStr(item, "detail"),
                    };
                }
                findings = list;
            },
            else => return error.InvalidReport,
        }
    }

    var blocking: usize = 0;
    for (findings) |f| {
        if (std.mem.eql(u8, f.severity, "block")) blocking += 1;
    }

    const counts = get(root, "counts");
    return .{
        .arena = arena,
        .schema = schema,
        .files_scanned = if (counts) |c| getInt(c, "files_scanned") else 0,
        .files_skipped = if (counts) |c| getInt(c, "files_skipped") else 0,
        .findings = findings,
        .blocking = blocking,
    };
}

test "parse counts blocking findings" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const bytes =
        \\{"schema":"kati-scan/2","counts":{"files_scanned":3,"files_skipped":1},"findings":[{"path":"a.zig","kind":"INVISIBLE_CHAR","severity":"block"},{"path":"b.md","kind":"MOJIBAKE_PATTERN","severity":"warn"}]}
    ;
    const r = try parse(arena.allocator(), bytes);
    try std.testing.expectEqual(@as(usize, 3), r.files_scanned);
    try std.testing.expectEqual(@as(usize, 1), r.files_skipped);
    try std.testing.expectEqual(@as(usize, 1), r.blocking);
}
