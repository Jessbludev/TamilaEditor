//! Native text hygiene scanner (Zig side of the gate).
//!
//! This is the primary gate for the publication pipeline: it needs no external
//! interpreter, it is deterministic and it is covered by unit tests. The Python
//! scanner (tools/scanner) is the deep pass: emoji tag smuggling, PNG metadata
//! and LSB statistics.
//!
//! Every finding carries a severity:
//!   block  - must stop a publication (hidden characters, bidi overrides,
//!            mojibake, invalid UTF-8, homoglyphs in source files)
//!   warn   - should be reviewed (exotic spaces, metadata)
//!   info   - informational (prose homoglyphs, symlinks)
//!
//! BIG O por frame: no aplica. Cold path: una pasada por el arbol en cada
//! release. Complejidad: O(bytes) por fichero, O(n) ficheros.

const std = @import("std");

pub const Severity = enum {
    block,
    warn,
    info,

    pub fn label(self: Severity) []const u8 {
        return @tagName(self);
    }
};

pub const Finding = struct {
    path: []const u8,
    line: u32 = 0,
    column: u32 = 0,
    kind: []const u8 = "",
    severity: Severity = .warn,
    codepoint: []const u8 = "",
    detail: []const u8 = "",
};

pub const HomoglyphPolicy = enum {
    latin_only,
    all,
    off,
};

pub const Policy = struct {
    max_file_bytes: u64 = 4 * 1024 * 1024,
    homoglyph_policy: HomoglyphPolicy = .latin_only,
    /// Paths the gate does not look at. The policy file is the only place
    /// that says what is excluded: the native and the deep pass share these
    /// patterns and match them the same way.
    exclude: []const []const u8 = &.{},
    /// Extensions treated as source: non-ASCII identifiers are a risk there.
    latin_only_extensions: []const []const u8 = &.{
        ".zig", ".zon", ".c",   ".h",   ".hpp", ".cpp", ".cc", ".cxx", ".rs",
        ".py",  ".sh",  ".mk",  ".json", ".toml", ".yml", ".yaml", ".cmake",
        ".nix", ".cfg", ".ini", ".fbs", ".proto",
    },
    prose_extensions: []const []const u8 = &.{ ".md", ".rst", ".txt", ".html", ".css", ".js", ".ts" },
};

/// Match a path against an exclusion pattern.
///
/// The semantics are the ones the deep pass (Python) implements, and both
/// passes must agree on them:
///
///   * "X/**" matches X and everything under it;
///   * "*" matches a run of characters that does not cross a "/";
///   * "**" matches any run of characters, including one with "/";
///   * a pattern without wildcards matches an exact path or a directory
///     prefix.
pub fn matchesPattern(pattern: []const u8, path: []const u8) bool {
    if (pattern.len == 0) return false;
    if (std.mem.endsWith(u8, pattern, "/**")) {
        return matchesSubtree(pattern[0 .. pattern.len - 3], path);
    }
    if (std.mem.indexOfScalar(u8, pattern, '*') != null) {
        return matchesGlob(pattern, path);
    }
    if (std.mem.eql(u8, path, pattern)) return true;
    if (path.len > pattern.len and
        std.mem.startsWith(u8, path, pattern) and
        path[pattern.len] == '/') return true;
    return false;
}

/// True when the path is the root of the subtree or lives inside it.
///
/// The candidate roots are the path prefixes that end at a "/" boundary.
fn matchesSubtree(base: []const u8, path: []const u8) bool {
    var start: usize = 0;
    while (true) {
        var end = start;
        while (end < path.len and path[end] != '/') : (end += 1) {}
        if (matchesGlob(base, path[0..end])) return true;
        if (end >= path.len) return false;
        start = end + 1;
    }
}

/// Glob match: "*" does not cross a "/", "**" does.
fn matchesGlob(pattern: []const u8, path: []const u8) bool {
    if (pattern.len == 0) return path.len == 0;
    if (pattern[0] == '*') {
        const is_double = pattern.len >= 2 and pattern[1] == '*';
        if (is_double) {
            const rest = pattern[2..];
            // "**/" may also stand for zero directories.
            if (rest.len > 0 and rest[0] == '/') {
                if (matchesGlob(rest[1..], path)) return true;
            }
            var i: usize = 0;
            while (i <= path.len) : (i += 1) {
                if (matchesGlob(rest, path[i..])) return true;
            }
            return false;
        }
        var i: usize = 0;
        while (true) {
            if (matchesGlob(pattern[1..], path[i..])) return true;
            if (i >= path.len or path[i] == '/') return false;
            i += 1;
        }
    }
    if (path.len == 0) return false;
    if (pattern[0] != path[0]) return false;
    return matchesGlob(pattern[1..], path[1..]);
}

test "exclusion patterns cover the subtree and the nested case" {
    // "X/**" matches X and everything under it.
    try std.testing.expect(matchesPattern("vendor/**", "vendor"));
    try std.testing.expect(matchesPattern("vendor/**", "vendor/imgui/imgui.cpp"));
    try std.testing.expect(!matchesPattern("vendor/**", "vendorx/imgui.cpp"));

    // A cache directory at any depth, and its contents.
    try std.testing.expect(matchesPattern("**/.zig-cache/**", "third_party/kati/zig/.zig-cache"));
    try std.testing.expect(matchesPattern("**/.zig-cache/**", "third_party/kati/zig/.zig-cache/z/abc"));
    try std.testing.expect(!matchesPattern("**/.zig-cache/**", "third_party/kati/zig/src"));

    // A plain directory prefix.
    try std.testing.expect(matchesPattern("platform/binary", "platform/binary/out"));
    try std.testing.expect(!matchesPattern("platform/binary", "platform/sdk"));

    // "*" does not cross a "/", "**" does.
    try std.testing.expect(matchesPattern("*.pyc", "foo.pyc"));
    try std.testing.expect(!matchesPattern("*.pyc", "a/foo.pyc"));
    try std.testing.expect(matchesPattern("**/*.pyc", "a/foo.pyc"));
}

/// Characters with no visible glyph that change how text reads.
pub const invisible_codepoints = [_]u32{
    0x00AD, 0x034F, 0x061C, 0x115F, 0x1160, 0x17B4, 0x17B5, 0x180E,
    0x200B, 0x200C, 0x200D, 0x200E, 0x200F, 0x202A, 0x202B, 0x202C,
    0x202D, 0x202E, 0x2060, 0x2061, 0x2062, 0x2063, 0x2064, 0x2066,
    0x2067, 0x2068, 0x2069, 0x206A, 0x206B, 0x206C, 0x206D, 0x206E,
    0x206F, 0x3164, 0xFEFF, 0xFFA0,
};

/// Unicode tag characters can smuggle ASCII payloads.
pub const tag_range_lo: u32 = 0xE0000;
pub const tag_range_hi: u32 = 0xE007F;

const Homoglyph = struct { cp: u21, ascii: u8 };

const cyrillic_homoglyphs = [_]Homoglyph{
    .{ .cp = 0x0410, .ascii = 'A' }, .{ .cp = 0x0430, .ascii = 'a' },
    .{ .cp = 0x0412, .ascii = 'B' }, .{ .cp = 0x0415, .ascii = 'E' },
    .{ .cp = 0x0435, .ascii = 'e' }, .{ .cp = 0x041A, .ascii = 'K' },
    .{ .cp = 0x043A, .ascii = 'k' }, .{ .cp = 0x041C, .ascii = 'M' },
    .{ .cp = 0x041D, .ascii = 'H' }, .{ .cp = 0x041E, .ascii = 'O' },
    .{ .cp = 0x043E, .ascii = 'o' }, .{ .cp = 0x0420, .ascii = 'P' },
    .{ .cp = 0x0440, .ascii = 'p' }, .{ .cp = 0x0421, .ascii = 'C' },
    .{ .cp = 0x0441, .ascii = 'c' }, .{ .cp = 0x0422, .ascii = 'T' },
    .{ .cp = 0x0443, .ascii = 'y' }, .{ .cp = 0x0425, .ascii = 'X' },
    .{ .cp = 0x0445, .ascii = 'x' }, .{ .cp = 0x0456, .ascii = 'i' },
    .{ .cp = 0x0406, .ascii = 'I' }, .{ .cp = 0x0458, .ascii = 'j' },
    .{ .cp = 0x0408, .ascii = 'J' }, .{ .cp = 0x0455, .ascii = 's' },
    .{ .cp = 0x0405, .ascii = 'S' }, .{ .cp = 0x0501, .ascii = 'd' },
    .{ .cp = 0x051B, .ascii = 'q' }, .{ .cp = 0x051D, .ascii = 'w' },
};

const greek_homoglyphs = [_]Homoglyph{
    .{ .cp = 0x0391, .ascii = 'A' }, .{ .cp = 0x0392, .ascii = 'B' },
    .{ .cp = 0x0395, .ascii = 'E' }, .{ .cp = 0x0396, .ascii = 'Z' },
    .{ .cp = 0x0397, .ascii = 'H' }, .{ .cp = 0x0399, .ascii = 'I' },
    .{ .cp = 0x039A, .ascii = 'K' }, .{ .cp = 0x039C, .ascii = 'M' },
    .{ .cp = 0x039D, .ascii = 'N' }, .{ .cp = 0x039F, .ascii = 'O' },
    .{ .cp = 0x03A1, .ascii = 'P' }, .{ .cp = 0x03A4, .ascii = 'T' },
    .{ .cp = 0x03A5, .ascii = 'Y' }, .{ .cp = 0x03A7, .ascii = 'X' },
    .{ .cp = 0x03BF, .ascii = 'o' }, .{ .cp = 0x03BD, .ascii = 'v' },
    .{ .cp = 0x03B9, .ascii = 'i' },
};

pub fn isInvisible(cp: u21) bool {
    for (invisible_codepoints) |c| {
        if (c == cp) return true;
    }
    if (cp >= tag_range_lo and cp <= tag_range_hi) return true;
    return false;
}

pub fn isBidi(cp: u21) bool {
    return (cp >= 0x202A and cp <= 0x202E) or (cp >= 0x2066 and cp <= 0x2069);
}

/// A NUL byte in the first 8 KiB is the standard binary heuristic.
pub fn isBinary(bytes: []const u8) bool {
    const window = @min(bytes.len, 8192);
    return std.mem.indexOfScalar(u8, bytes[0..window], 0) != null;
}

pub fn homoglyphReplacement(cp: u21) ?u8 {
    for (cyrillic_homoglyphs) |entry| {
        if (entry.cp == cp) return entry.ascii;
    }
    for (greek_homoglyphs) |entry| {
        if (entry.cp == cp) return entry.ascii;
    }
    return null;
}

fn extensionOf(path: []const u8) []const u8 {
    const base = std.fs.path.basename(path);
    const dot = std.mem.lastIndexOfScalar(u8, base, '.') orelse return "";
    return base[dot..];
}

pub fn homoglyphSeverity(policy: Policy, path: []const u8) ?Severity {
    return switch (policy.homoglyph_policy) {
        .off => null,
        .all => .block,
        .latin_only => blk: {
            const ext = extensionOf(path);
            for (policy.latin_only_extensions) |e| {
                if (std.mem.eql(u8, ext, e)) break :blk .block;
            }
            for (policy.prose_extensions) |e| {
                if (std.mem.eql(u8, ext, e)) break :blk .info;
            }
            break :blk .warn;
        },
    };
}

/// Mojibake signature on decoded characters.
///
/// A UTF-8 sequence read as latin-1/cp1252 leaves a lead character followed
/// by characters that only appear in the Latin-1 supplement:
///   U+00C2 U+00C3  + U+0080..U+00BF
///   U+00E2        + U+0080..U+009F or U+20AC
///   U+00F0        + U+0090..U+009F
///
/// The rule works on codepoints, not on bytes: a byte level rule would also
/// flag legitimate characters such as U+200B ZERO WIDTH SPACE, whose lead byte
/// is the same 0xE2.
pub fn mojibakeLead(cp: u21, next: ?u21) bool {
    switch (cp) {
        0x00C2, 0x00C3 => {
            const n = next orelse return false;
            return n >= 0x0080 and n <= 0x00BF;
        },
        0x00E2 => {
            const n = next orelse return false;
            return (n >= 0x0080 and n <= 0x009F) or n == 0x20AC;
        },
        0x00F0 => {
            const n = next orelse return false;
            return n >= 0x0090 and n <= 0x009F;
        },
        else => return false,
    }
}

/// Decode the codepoint that starts at index i. Null when invalid.
fn decodeAt(bytes: []const u8, i: usize) ?struct { cp: u21, len: usize } {
    if (i >= bytes.len) return null;
    const b = bytes[i];
    if (b < 0x80) return .{ .cp = b, .len = 1 };
    const len = std.unicode.utf8ByteSequenceLength(b) catch return null;
    if (i + len > bytes.len) return null;
    const cp = std.unicode.utf8Decode(bytes[i .. i + len]) catch return null;
    return .{ .cp = cp, .len = len };
}

/// Scan decoded text. Assumes valid UTF-8 (scanBytes covers the rest).
pub fn scanText(
    gpa: std.mem.Allocator,
    bytes: []const u8,
    path: []const u8,
    policy: Policy,
) ![]Finding {
    var list = std.array_list.Managed(Finding).init(gpa);
    var line: u32 = 1;
    var col: u32 = 1;
    const hom_sev = homoglyphSeverity(policy, path);

    var i: usize = 0;
    while (i < bytes.len) {
        const b = bytes[i];
        if (b == '\n') {
            line += 1;
            col = 1;
            i += 1;
            continue;
        }
        if (b < 0x80) {
            i += 1;
            col += 1;
            continue;
        }
        const len = std.unicode.utf8ByteSequenceLength(b) catch {
            try list.append(.{
                .path = path, .line = line, .column = col,
                .kind = "INVALID_UTF8", .severity = .block,
                .codepoint = "UTF-8", .detail = "secuencia UTF-8 invalida",
            });
            i += 1;
            col += 1;
            continue;
        };
        if (i + len > bytes.len) {
            try list.append(.{
                .path = path, .line = line, .column = col,
                .kind = "INVALID_UTF8", .severity = .block,
                .codepoint = "UTF-8", .detail = "secuencia UTF-8 truncada",
            });
            break;
        }
        const cp = std.unicode.utf8Decode(bytes[i .. i + len]) catch {
            try list.append(.{
                .path = path, .line = line, .column = col,
                .kind = "INVALID_UTF8", .severity = .block,
                .codepoint = "UTF-8", .detail = "secuencia UTF-8 invalida",
            });
            i += 1;
            col += 1;
            continue;
        };

        // The strings live in the allocator, not on the stack: they are stored
        // in the findings, which outlive this iteration.
        const hex = try std.fmt.allocPrint(gpa, "U+{X:0>4}", .{cp});

        if (isInvisible(cp)) {
            try list.append(.{
                .path = path, .line = line, .column = col,
                .kind = if (isBidi(cp)) "BIDI_OVERRIDE" else "INVISIBLE_CHAR",
                .severity = .block, .codepoint = hex,
                .detail = "caracter oculto, de formato o espacio no estandar",
            });
        } else if (cp == 0xFFFD) {
            try list.append(.{
                .path = path, .line = line, .column = col,
                .kind = "MOJIBAKE_REPLACEMENT", .severity = .block,
                .codepoint = hex, .detail = "bytes UTF-8 invalidos",
            });
        } else if (hom_sev) |sev| {
            if (homoglyphReplacement(cp)) |repl| {
                const detail = try std.fmt.allocPrint(gpa, "posible homografo de '{c}'", .{repl});
                try list.append(.{
                    .path = path, .line = line, .column = col,
                    .kind = "HOMOGLYPH", .severity = sev, .codepoint = hex, .detail = detail,
                });
            }
        }

        if (decodeAt(bytes, i + len)) |following| {
            if (mojibakeLead(cp, following.cp)) {
                const detail = try std.fmt.allocPrint(gpa, "secuencia de mojibake (U+{X:0>4} U+{X:0>4})", .{ cp, following.cp });
                try list.append(.{
                    .path = path, .line = line, .column = col,
                    .kind = "MOJIBAKE_PATTERN", .severity = .block,
                    .codepoint = "MOJIBAKE", .detail = detail,
                });
            }
        }

        i += len;
        col += 1;
    }

    std.mem.sort(Finding, list.items, {}, struct {
        fn lessThan(_: void, a: Finding, b: Finding) bool {
            if (a.line != b.line) return a.line < b.line;
            if (a.column != b.column) return a.column < b.column;
            return std.mem.lessThan(u8, a.kind, b.kind);
        }
    }.lessThan);
    return list.toOwnedSlice();
}

/// Produce a cleaned copy of the text. The source file is never modified.
pub fn sanitize(gpa: std.mem.Allocator, bytes: []const u8, path: []const u8, policy: Policy) ![]u8 {
    const hom_sev = homoglyphSeverity(policy, path);
    var out = std.array_list.Managed(u8).init(gpa);
    var i: usize = 0;
    while (i < bytes.len) {
        const b = bytes[i];
        if (b < 0x80) {
            try out.append(b);
            i += 1;
            continue;
        }
        const len = std.unicode.utf8ByteSequenceLength(b) catch {
            i += 1;
            continue;
        };
        if (i + len > bytes.len) break;
        const cp = std.unicode.utf8Decode(bytes[i .. i + len]) catch {
            i += 1;
            continue;
        };
        if (isInvisible(cp)) {
            i += len;
            continue;
        }
        if (cp == 0x20 or cp == 0x09 or cp == 0x0A or cp == 0x0D) {
            try out.appendSlice(bytes[i .. i + len]);
            i += len;
            continue;
        }
        if (hom_sev == .block) {
            if (homoglyphReplacement(cp)) |repl| {
                try out.append(repl);
                i += len;
                continue;
            }
        }
        try out.appendSlice(bytes[i .. i + len]);
        i += len;
    }
    return out.toOwnedSlice();
}

test "zero width space is a blocking finding" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const bytes = "const a = \u{200B}1;";
    const findings = try scanText(arena.allocator(), bytes, "a.zig", .{});
    try std.testing.expectEqual(@as(usize, 1), findings.len);
    try std.testing.expectEqual(Severity.block, findings[0].severity);
    try std.testing.expectEqualStrings("INVISIBLE_CHAR", findings[0].kind);
}

test "zero width space is not reported as mojibake" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    // U+200B encodes as E2 80 8B: a byte level rule would flag it too.
    const bytes = "const a = \u{200B}1;";
    const findings = try scanText(arena.allocator(), bytes, "a.zig", .{});
    for (findings) |f| {
        try std.testing.expect(!std.mem.eql(u8, f.kind, "MOJIBAKE_PATTERN"));
    }
}

test "bidi override is reported as such" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const bytes = "safe\u{202E}reversed";
    const findings = try scanText(arena.allocator(), bytes, "a.zig", .{});
    try std.testing.expectEqual(@as(usize, 1), findings.len);
    try std.testing.expectEqualStrings("BIDI_OVERRIDE", findings[0].kind);
}

test "cyrillic homoglyph blocks in source but is info in prose" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const bytes = "const a = \u{0410}1;";
    const in_src = try scanText(arena.allocator(), bytes, "a.zig", .{});
    try std.testing.expectEqual(Severity.block, in_src[0].severity);
    const in_doc = try scanText(arena.allocator(), bytes, "a.md", .{});
    try std.testing.expectEqual(Severity.info, in_doc[0].severity);
}

test "mojibake signature is detected" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const bytes = "caf\u{00C3}\u{00A9}";
    const findings = try scanText(arena.allocator(), bytes, "a.txt", .{});
    var found = false;
    for (findings) |f| {
        if (std.mem.eql(u8, f.kind, "MOJIBAKE_PATTERN")) found = true;
    }
    try std.testing.expect(found);
}

test "plain ascii produces no findings" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const findings = try scanText(arena.allocator(), "const a = 1;\n", "a.zig", .{});
    try std.testing.expectEqual(@as(usize, 0), findings.len);
}

test "sanitize removes the invisible characters and keeps the rest" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const bytes = "const a = \u{200B}1;\n";
    const clean = try sanitize(arena.allocator(), bytes, "a.zig", .{});
    try std.testing.expectEqualStrings("const a = 1;\n", clean);
}

test "binary detection uses the NUL heuristic" {
    try std.testing.expect(isBinary("abc\x00def"));
    try std.testing.expect(!isBinary("abc def"));
}
