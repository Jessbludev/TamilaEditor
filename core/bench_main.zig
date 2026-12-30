// Driver local del arnés (no forma parte del repo): fija la raíz del módulo
// en core/ para que el bench pueda importar ../audio/dsp/*.zig como en el repo.
const std = @import("std");
const bench = @import("bench/audio_bench.zig");

pub fn main(init: std.process.Init) !void {
    return bench.main(init);
}
