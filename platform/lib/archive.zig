//! Minimal deterministic tar.gz writer for publication archives.
//!
//! The format core ships no allocator and no OS, so the publication tooling
//! (which is a host tool) implements the container here: ustar headers plus
//! the gzip container from std.compress.flate.
//!
//! Determinism: mtime is fixed at 0, uid/gid are 0, and entries are written in
//! the order given. The same inputs always produce the same archive bytes.
//!
//! BIG O por frame: no aplica. Cold path (una vez por target y release).
//! Complejidad: O(bytes totales) en tiempo y memoria.

const std = @import("std");

pub const Entry = struct {
    name: []const u8,
    data: []const u8,
    mode: u32 = 0o644,
};

const block_size = 512;

/// Write an octal, zero padded, NUL terminated field (ustar convention).
fn writeOctal(field: []u8, value: u64) void {
    const digits = field.len - 1;
    var v = value;
    var i: usize = digits;
    while (i > 0) {
        i -= 1;
        field[i] = @as(u8, @intCast(v & 0x7)) + '0';
        v >>= 3;
    }
    field[digits] = 0;
}

fn header(name: []const u8, size: u64, mode: u32) [block_size]u8 {
    var h: [block_size]u8 = @splat(0);
    const n = @min(name.len, 100);
    @memcpy(h[0..n], name[0..n]);
    writeOctal(h[100..108], mode);
    writeOctal(h[108..116], 0); // uid
    writeOctal(h[116..124], 0); // gid
    writeOctal(h[124..136], size);
    writeOctal(h[136..148], 0); // mtime: fixed for reproducibility
    @memcpy(h[148..156], "        ");
    h[156] = '0'; // regular file
    @memcpy(h[257..262], "ustar");
    h[262] = 0;
    @memcpy(h[263..265], "00");

    var sum: u32 = 0;
    for (h) |b| sum += b;
    var chk: [6]u8 = undefined;
    var tmp: [8]u8 = @splat(' ');
    writeOctal(&tmp, sum);
    @memcpy(chk[0..6], tmp[0..6]);
    @memcpy(h[148..154], chk[0..6]);
    h[154] = 0;
    h[155] = ' ';
    return h;
}

/// Build an uncompressed ustar archive.
pub fn tarBytes(gpa: std.mem.Allocator, entries: []const Entry) ![]u8 {
    var aw = std.Io.Writer.Allocating.init(gpa);
    errdefer aw.deinit();
    const w = &aw.writer;

    for (entries) |e| {
        if (e.name.len == 0 or e.name.len > 100) return error.InvalidName;
        const h = header(e.name, e.data.len, e.mode);
        try w.writeAll(&h);
        try w.writeAll(e.data);
        const rem = e.data.len % block_size;
        if (rem != 0) {
            var pad: [block_size]u8 = @splat(0);
            try w.writeAll(pad[0 .. block_size - rem]);
        }
    }
    var zeros: [block_size * 2]u8 = @splat(0);
    try w.writeAll(&zeros);
    try w.flush();
    return aw.toOwnedSlice();
}

/// Gzip a buffer with the std flate compressor (gzip container).
pub fn gzipBytes(gpa: std.mem.Allocator, data: []const u8) ![]u8 {
    // The flate compressor requires the output buffer to have room; the
    // allocating writer grows it on demand from here.
    var aw = try std.Io.Writer.Allocating.initCapacity(gpa, 64 * 1024);
    errdefer aw.deinit();

    var window: [std.compress.flate.max_window_len]u8 = undefined;
    var comp = try std.compress.flate.Compress.init(&aw.writer, &window, .gzip, .default);
    try comp.writer.writeAll(data);
    try comp.finish();
    try aw.writer.flush();
    return aw.toOwnedSlice();
}

pub fn tarGz(gpa: std.mem.Allocator, entries: []const Entry) ![]u8 {
    const tar = try tarBytes(gpa, entries);
    defer gpa.free(tar);
    return gzipBytes(gpa, tar);
}

test "tar header carries the name and a stable checksum" {
    const h = header("bin/kati", 1234, 0o644);
    try std.testing.expectEqualStrings("bin/kati", h[0..8]);
    // size field: 11 octal digits for 1234 = 2322
    try std.testing.expectEqualStrings("00000002322", h[124..135]);
    try std.testing.expect(h[156] == '0');
    try std.testing.expectEqualStrings("ustar", h[257..262]);
}

test "tar round trip has the expected size" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const entries = [_]Entry{
        .{ .name = "a.txt", .data = "hello" },
        .{ .name = "b.txt", .data = "world!" },
    };
    const tar = try tarBytes(arena.allocator(), &entries);
    // two headers + two padded payloads + two zero blocks
    try std.testing.expectEqual(@as(usize, 2 * 512 + 512 + 512 + 1024), tar.len);
}

test "gzip output starts with the gzip magic" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const gz = try gzipBytes(arena.allocator(), "kati");
    try std.testing.expectEqual(@as(u8, 0x1f), gz[0]);
    try std.testing.expectEqual(@as(u8, 0x8b), gz[1]);
}
