//! tamila-bake <script.lua> <salida.pbr>
const std = @import("std");
const bake = @import("bake");

pub fn main(init: std.process.Init) !void {
    const gpa = init.arena.allocator();
    const args = try init.minimal.args.toSlice(gpa);
    if (args.len != 3) {
        std.debug.print("uso: tamila-bake <script.lua> <salida.pbr>\n", .{});
        std.process.exit(2);
    }
    const script = try std.Io.Dir.cwd().readFileAlloc(init.io, args[1], gpa, .limited(1 << 20));
    const out = try gpa.alignedAlloc(u8, .@"64", bake.max_bank_bytes);
    var diag: bake.Diagnostic = .{};
    const bytes = bake.bake(gpa, script, out, &diag) catch |err| {
        std.debug.print("{s}: {s} {s}\n", .{ args[1], @errorName(err), diag.message() });
        std.process.exit(1);
    };
    try std.Io.Dir.cwd().writeFile(init.io, .{ .sub_path = args[2], .data = bytes });
}
