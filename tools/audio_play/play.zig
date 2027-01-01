//! tamila-play <banco.pbr> [segundos]: reproduce un banco por el dispositivo.
const std = @import("std");
const audio = @import("audio");

extern fn tamila_dev_open(rate: u32, fill: *const fn (?*anyopaque, [*]f32, u32) callconv(.c) void, user: ?*anyopaque, null_backend: c_int) ?*anyopaque;
extern fn tamila_dev_close(dev: *anyopaque) void;
extern fn tamila_dev_sleep(ms: u32) void;

const Player = struct {
    pull: audio.pull.Pull,
    /// Frames entregados; lo lee el hilo de control.
    played: std.atomic.Value(u64) = .init(0),

    fn fill(user: ?*anyopaque, out: [*]f32, frames: u32) callconv(.c) void {
        const self: *Player = @ptrCast(@alignCast(user.?));
        self.pull.fill(out[0..frames]);
        _ = self.played.fetchAdd(frames, .release);
    }
};

/// Reproduce `frames` del banco ya cargado en `rt` y cierra el dispositivo.
fn play(rt: *audio.runtime.Runtime, rate: u32, frames: u64, null_backend: bool) error{Device}!u64 {
    var player = Player{ .pull = .{ .rt = rt } };
    const dev = tamila_dev_open(rate, Player.fill, &player, @intFromBool(null_backend)) orelse return error.Device;
    defer tamila_dev_close(dev);
    var idle: u32 = 0;
    var seen: u64 = 0;
    while (seen < frames) {
        tamila_dev_sleep(10);
        const now = player.played.load(.acquire);
        idle = if (now == seen) idle + 1 else 0;
        if (idle > 200) return error.Device; // 2 s sin callbacks
        seen = now;
    }
    return seen;
}

pub fn main(init: std.process.Init) !void {
    const gpa = init.arena.allocator();
    const args = try init.minimal.args.toSlice(gpa);
    if (args.len < 2 or args.len > 3) {
        std.debug.print("uso: tamila-play <banco.pbr> [segundos]\n", .{});
        std.process.exit(2);
    }
    const seconds: u32 = if (args.len == 3) try std.fmt.parseInt(u32, args[2], 10) else 2;
    const bytes = try std.Io.Dir.cwd().readFileAllocOptions(init.io, args[1], gpa, .limited(64 << 20), .@"64", null);
    const bank = try audio.reader.Bank.load(bytes);

    const rt = try gpa.create(audio.runtime.Runtime);
    rt.* = audio.runtime.Runtime.init();
    try rt.loadBank(bank);
    _ = play(rt, bank.meta.sample_rate, @as(u64, bank.meta.sample_rate) * seconds, false) catch {
        std.debug.print("no hay dispositivo de audio disponible\n", .{});
        std.process.exit(1);
    };
}

test "el dispositivo nulo consume el banco por el callback" {
    const graph = [_]audio.schema.GraphNode{.{ .id = 0, .kind = 0, .input = audio.schema.GraphNode.none, ._pad = 0, .freq = 220, .cutoff = 1000, .q = 0.7, .gain = 1 }};
    var buf: [1024]u8 align(64) = undefined;
    const meta = audio.schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 0, .loop_start = 0, .loop_end = 0, .node_count = 1, .flags = 0 };
    const bank = try audio.reader.Bank.load(buf[0..try audio.writer.write(&buf, .{ .meta = meta, .graph = &graph })]);
    const rt = try std.testing.allocator.create(audio.runtime.Runtime);
    defer std.testing.allocator.destroy(rt);
    rt.* = audio.runtime.Runtime.init();
    try rt.loadBank(bank);
    const played = try play(rt, 48000, 4800, true);
    try std.testing.expect(played >= 4800);
    try std.testing.expect(rt.frame >= 4800);
}
