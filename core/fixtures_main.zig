// Driver local del arnés de fixtures (no forma parte del repo).
const std = @import("std");
const fx = @import("bench/render_fixtures.zig");

pub fn main(init: std.process.Init) !void {
    return fx.main(init);
}
