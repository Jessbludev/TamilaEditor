//! Minimal JSON writer for the Build SDK reports.
//!
//! The standard stringifier is fine for plain data, but the reports have to
//! be byte stable across Zig versions and free of surprises, so the Build SDK
//! writes them directly. Output is deterministic: keys in a fixed order,
//! two space indent, UTF-8 without escaping non ASCII.

const std = @import("std");

pub fn writeString(w: *std.Io.Writer, s: []const u8) !void {
    try w.writeByte('"');
    for (s) |c| {
        switch (c) {
            '"' => try w.writeAll("\\\""),
            '\\' => try w.writeAll("\\\\"),
            '\n' => try w.writeAll("\\n"),
            '\r' => try w.writeAll("\\r"),
            '\t' => try w.writeAll("\\t"),
            0x00...0x08, 0x0B, 0x0C, 0x0E...0x1F => try w.print("\\u{x:0>4}", .{c}),
            else => try w.writeByte(c),
        }
    }
    try w.writeByte('"');
}

pub fn field(w: *std.Io.Writer, name: []const u8, value: []const u8) !void {
    try writeString(w, name);
    try w.writeAll(": ");
    try writeString(w, value);
}

pub fn fieldBool(w: *std.Io.Writer, name: []const u8, value: bool) !void {
    try writeString(w, name);
    try w.writeAll(": ");
    try w.writeAll(if (value) "true" else "false");
}

pub fn fieldInt(w: *std.Io.Writer, name: []const u8, value: u64) !void {
    try writeString(w, name);
    try w.writeAll(": ");
    try w.print("{d}", .{value});
}

test "strings are escaped" {
    var aw = std.Io.Writer.Allocating.init(std.testing.allocator);
    defer aw.deinit();
    try writeString(&aw.writer, "a\"b");
    try std.testing.expectEqualStrings("\"a\\\"b\"", aw.written());
}
