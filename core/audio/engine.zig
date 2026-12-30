//! Motor de audio — H1: el ciclo mínimo que produce audio.
//!
//! BIG O por quantum:
//!   Render           : O(N log N) con N = tamaño de la FFT (512 en H1); 1 hop por quantum.
//!   Fuente           : O(1) por muestra (PolyBLEP, fase en f64).
//!   Sink PCM         : O(1) por muestra.
//! Memoria: buffers en línea dentro del tipo; cero asignaciones en el callback.
//!
//! H1 no tiene grafo: la cadena es fija (fuente -> STFT/OLA -> sink PCM). El grafo con
//! swap atómico, el SPSC y las voces llegan en H2.
//!
//! Parámetros por defecto: 48 kHz, quantum 128 frames (2.67 ms), FFT de 512 con hop 128
//! (un hop por quantum) y latencia de algoritmo de N - H = 384 muestras = 8 ms.

const std = @import("std");
const stft_mod = @import("dsp/stft.zig");
const polyblep = @import("dsp/polyblep.zig");
const pcm = @import("sink/pcm.zig");

pub const Options = struct {
    sample_rate: f64 = 48000.0,
    freq: f64 = 440.0,
    amp: f64 = 0.5,
    shape: polyblep.Shape = .saw,
};

pub fn Engine(comptime N: usize, comptime H: usize) type {
    const S = stft_mod.Stft(N, H);
    return struct {
        const Self = @This();

        stft: S,
        sink: pcm.Pcm,
        osc: polyblep.Osc,

        pub fn init(opts: Options) Self {
            return .{
                .stft = S.init(.{}),
                .sink = .{ .gain = 1.0 },
                .osc = polyblep.Osc.init(@floatCast(opts.sample_rate), @floatCast(opts.freq), opts.shape),
            };
        }

        /// Renderiza un quantum: out lleva H muestras (el quantum). O(N log N).
        pub fn render(self: *Self, out: []f32) void {
            std.debug.assert(out.len == H);
            var buf: [H]f64 = undefined;
            for (&buf) |*o| o.* = self.osc.next();
            var mixed: [H]f64 = undefined;
            self.stft.process(&buf, &mixed);
            self.sink.write(&mixed, out);
        }

        /// Latencia de algoritmo del STFT en muestras (el pre-roll a descartar).
        pub const latency_samples = N - H;
    };
}

test "el motor renderiza un quantum y es determinista" {
    var e = Engine(512, 128).init(.{});
    var a: [128]f32 = undefined;
    var b: [128]f32 = undefined;
    e.render(&a);
    var e2 = Engine(512, 128).init(.{});
    e2.render(&b);
    for (a, b) |x, y| try std.testing.expectEqual(x, y);
}

test "el pre-roll del motor son ceros" {
    var e = Engine(512, 128).init(.{});
    var out: [128]f32 = undefined;
    e.render(&out);
    for (out) |v| try std.testing.expectApproxEqAbs(0.0, v, 1e-6);
}
