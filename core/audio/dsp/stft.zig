//! STFT + overlap-add (WOLA) para el camino de audio.
//!
//! BIG O por quantum:
//!   Hop             : O(N log N) con N = tamaño de la FFT (512 en H1).
//!   Desplazamiento  : O(N) por hop (la ventana deslizante del acumulador).
//!   Latencia        : N - H muestras de algoritmo (384 con N=512, H=128 = 8 ms a 48 kHz).
//! Memoria: buffers en línea dentro del tipo; cero asignaciones en el callback.
//!
//! El par analisis/sintesis usa la misma ventana: la suma efectiva es la suma de w al
//! cuadrado, y la normalización COLA se calcula (no se supone) en la init.

const std = @import("std");
const fft_mod = @import("fft.zig");
const window_mod = @import("window.zig");

pub const Options = struct {
    kind: window_mod.Kind = .hann,
    beta: f64 = 8.0,
};

pub fn Stft(comptime N: usize, comptime H: usize) type {
    comptime {
        if (N < 4 or (N & (N - 1)) != 0) @compileError("N debe ser potencia de dos >= 4");
        if (H == 0 or N % H != 0) @compileError("H debe dividir N");
        if (H > N / 2) @compileError("H mayor que N/2: la ventana no cubre el solape");
    }
    const F = fft_mod.Fft(N);
    return struct {
        const Self = @This();

        inbuf: [N]f64 = undefined,
        ana: [N]f64 = undefined,
        syn: [N]f64 = undefined,
        acc: [N + H]f64 = undefined,
        re: [N]f64 = undefined,
        im: [N]f64 = undefined,
        norm: f64 = 1.0,

        /// Prepara ventanas y normalización. Ruta: control (init). O(N).
        pub fn init(opts: Options) Self {
            var self = Self{};
            window_mod.fill(opts.kind, &self.ana, opts.beta);
            window_mod.fill(opts.kind, &self.syn, opts.beta);
            @memset(&self.inbuf, 0);
            @memset(&self.acc, 0);
            const s = window_mod.colaSum2(&self.ana, H);
            self.norm = if (s > 0) 1.0 / s else 1.0;
            return self;
        }

        /// Consume H muestras y produce H muestras. O(N log N) por hop.
        /// La salida va retrasada (N - H) muestras respecto a la entrada; el pre-roll son ceros.
        pub fn process(self: *Self, input: []const f64, output: []f64) void {
            std.debug.assert(input.len == H and output.len == H);
            // 1) ventana deslizante de entrada: las ultimas N muestras
            @memmove(self.inbuf[0 .. N - H], self.inbuf[H..N]);
            @memcpy(self.inbuf[N - H ..], input);
            // 2) ventana de analisis -> espectro
            for (0..N) |i| {
                self.re[i] = self.inbuf[i] * self.ana[i];
                self.im[i] = 0;
            }
            F.forward(&self.re, &self.im);
            // 3) vuelta al dominio del tiempo
            F.inverse(&self.re, &self.im);
            // 4) ventana de sintesis y normalizacion COLA
            for (0..N) |i| {
                self.re[i] = self.re[i] * self.syn[i] * self.norm;
                self.im[i] = 0;
            }
            // 5) overlap-add: el frame entra en el acumulador
            for (0..N) |i| self.acc[i] += self.re[i];
            // 6) las H muestras mas antiguas del acumulador estan completas
            @memcpy(output, self.acc[0..H]);
            // 7) deslizar el acumulador
            @memmove(self.acc[0..N], self.acc[H .. N + H]);
        }

        /// Retardo de algoritmo en muestras: el pre-roll que hay que descartar.
        pub const latency_samples = N - H;
    };
}

test "el round trip STFT/OLA reproduce la entrada (residual por debajo de -120 dBFS)" {
    const n = 512;
    const h = 128;
    var stft = Stft(n, h).init(.{});
    var prng = std.Random.DefaultPrng.init(99);
    const rnd = prng.random();
    var input: [h * 40]f64 = undefined;
    for (0..h * 40) |i| input[i] = rnd.float(f64) * 2.0 - 1.0;

    var out: [h * 40]f64 = undefined;
    var pos: usize = 0;
    while (pos + h <= input.len) : (pos += h) {
        stft.process(input[pos .. pos + h], out[pos .. pos + h]);
    }

    const delay = n - h;
    var e2: f64 = 0;
    var peak: f64 = 0;
    const usable = input.len - delay;
    for (0..usable) |i| {
        const e = input[i] - out[i + delay];
        e2 += e * e;
        peak = @max(peak, @abs(e));
    }
    const rms = @sqrt(e2 / @as(f64, @floatFromInt(usable)));
    const dbfs = 20.0 * std.math.log10(rms);
    try std.testing.expect(dbfs < -120.0);
    try std.testing.expect(peak < 1e-5);
}

test "el pre-roll del STFT es cero" {
    const n = 512;
    const h = 128;
    var stft = Stft(n, h).init(.{});
    var input: [h]f64 = undefined;
    for (0..h) |i| input[i] = 1.0;
    var out: [h]f64 = undefined;
    stft.process(&input, &out);
    for (out) |v| try std.testing.expectApproxEqAbs(0.0, v, 1e-12);
}
