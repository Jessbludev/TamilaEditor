//! Sink PCM: la salida del motor en un buffer del caller.
//!
//! BIG O por quantum:
//!   Write            : O(frames) — una multiplicación y una conversión por muestra.
//!   WriteClipped     : O(frames) — idem, con saturación a [-1, 1].
//! Memoria: cero; los buffers son del caller.
//!
//! Este sink es el de editor y bake (PCM directo, render exacto y determinista). El sink
//! espacial (OpenAL Soft) es otro módulo y sólo entra en el runtime.

const std = @import("std");

pub const Pcm = struct {
    gain: f64 = 1.0,

    /// Escribe src (f64) en dst (f32) aplicando la ganancia. O(frames).
    pub fn write(self: *const Pcm, src: []const f64, dst: []f32) void {
        std.debug.assert(src.len == dst.len);
        const g = self.gain;
        for (src, dst) |s, *d| d.* = @floatCast(s * g);
    }

    /// Igual, pero saturando a [-1, 1]. O(frames).
    pub fn writeClipped(self: *const Pcm, src: []const f64, dst: []f32) void {
        std.debug.assert(src.len == dst.len);
        const g = self.gain;
        for (src, dst) |s, *d| {
            const v = @min(@max(s * g, -1.0), 1.0);
            d.* = @floatCast(v);
        }
    }
};

test "el sink PCM aplica ganancia y saturacion" {
    const s = Pcm{ .gain = 2.0 };
    const src = [_]f64{ 0.25, -0.25, 1.0 };
    var dst: [3]f32 = undefined;
    s.write(&src, &dst);
    try std.testing.expectApproxEqAbs(0.5, dst[0], 1e-6);
    try std.testing.expectApproxEqAbs(-0.5, dst[1], 1e-6);
    try std.testing.expectApproxEqAbs(2.0, dst[2], 1e-6);
    s.writeClipped(&src, &dst);
    try std.testing.expectApproxEqAbs(1.0, dst[2], 1e-6);
}
