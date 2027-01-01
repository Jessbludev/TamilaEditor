//! Adaptador entre el runtime (quantum fijo de 128) y un dispositivo que pide
//! cualquier numero de frames. Corre en el callback de audio.
//!
//! BIG O: O(frames) mas el render de los quantums necesarios.
//! Memoria: un quantum en linea; cero asignaciones.

const std = @import("std");
const runtime = @import("../runtime.zig");

pub const Pull = struct {
    rt: *runtime.Runtime,
    buf: [runtime.quantum]f32 = undefined,
    /// Muestras de `buf` ya entregadas.
    pos: usize = runtime.quantum,

    /// Llena `out` (mono f32), saturado a [-1, 1].
    pub fn fill(self: *Pull, out: []f32) void {
        var done: usize = 0;
        while (done < out.len) {
            if (self.pos == runtime.quantum) {
                self.rt.render(&self.buf);
                self.pos = 0;
            }
            const n = @min(out.len - done, runtime.quantum - self.pos);
            for (self.buf[self.pos..][0..n], out[done..][0..n]) |s, *d| d.* = std.math.clamp(s, -1.0, 1.0);
            self.pos += n;
            done += n;
        }
    }
};

test "el troceado del dispositivo no cambia ni una muestra" {
    var a = runtime.Runtime.init();
    try a.buildDefault(48000);
    a.curves[0].setPoints(&.{.{ .frame = 0, .value = 1 }});
    var b = runtime.Runtime.init();
    try b.buildDefault(48000);
    b.curves[0].setPoints(&.{.{ .frame = 0, .value = 1 }});
    var pa = Pull{ .rt = &a };
    var pb = Pull{ .rt = &b };
    var whole: [4096]f32 = undefined;
    var pieces: [4096]f32 = undefined;
    pa.fill(&whole);
    var prng = std.Random.DefaultPrng.init(3);
    var i: usize = 0;
    while (i < pieces.len) {
        const n = @min(pieces.len - i, prng.random().intRangeAtMost(usize, 1, 700));
        pb.fill(pieces[i..][0..n]);
        i += n;
    }
    try std.testing.expectEqualSlices(f32, &whole, &pieces);
}
