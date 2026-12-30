//! FFT de tamaño fijo para el camino de audio.
//!
//! BIG O por quantum:
//!   FFT forward/inv  : O(N log N) con N = tamaño de la FFT (512 en H1, hop 128 = 1 quantum).
//!   Twiddles          : O(1) — tabla en comptime, 0 bytes en runtime.
//! Memoria: buffers del caller; cero asignaciones en el callback.
//!
//! Decisión de diseño (medida, no supuesta): el algoritmo es radix-2 DIT. La ruta FFT
//! completa del motor mide menos del 1 % de un core (ver core/bench/audio_bench.zig), así que
//! radix-4 / split-radix queda como candidato sin aplicar: la regla del proyecto es que
//! tocar el algoritmo cuando el presupuesto lo cubre es riesgo sin retorno. Si algún día el
//! FFT entra en el camino caliente por muestra, el candidato pasa a radix-4 con la misma API
//! y se mide antes/después antes de aceptarlo.

const std = @import("std");

pub const Error = error{InvalidLength};

/// Tabla de twiddles calculada en comptime: e^{-2πi m/N} para m en 0..N/2-1.
fn Twiddles(comptime N: usize) struct { cos: [N / 2]f64, sin: [N / 2]f64 } {
    var c: [N / 2]f64 = undefined;
    var s: [N / 2]f64 = undefined;
    comptime {
        // la tabla se genera en comptime: el presupuesto de ramas de la evaluacion
        // comptime se agota con N grande (4096 -> 2048 iteraciones).
        @setEvalBranchQuota(400000);
        for (0..N / 2) |m| {
            const ang = -2.0 * std.math.pi * @as(f64, @floatFromInt(m)) / @as(f64, @floatFromInt(N));
            c[m] = std.math.cos(ang);
            s[m] = std.math.sin(ang);
        }
    }
    return .{ .cos = c, .sin = s };
}

/// FFT de tamaño fijo N (potencia de dos). La tabla de twiddles vive en comptime.
pub fn Fft(comptime N: usize) type {
    comptime {
        if (N < 2 or (N & (N - 1)) != 0) @compileError("N debe ser potencia de dos >= 2");
    }
    const tw = comptime Twiddles(N);
    return struct {
        const Self = @This();

        /// FFT in-place, signo negativo. O(N log N).
        pub fn forward(re: []f64, im: []f64) void {
            std.debug.assert(re.len == N and im.len == N);
            bitReverse(re, im);
            var len: usize = 2;
            while (len <= N) : (len <<= 1) {
                const half = len / 2;
                const step = N / len;
                var i: usize = 0;
                while (i < N) : (i += len) {
                    var k: usize = 0;
                    while (k < half) : (k += 1) {
                        const idx = k * step;
                        const wr = tw.cos[idx];
                        const wi = tw.sin[idx];
                        const a = i + k;
                        const b = a + half;
                        const tr = re[b];
                        const ti = im[b];
                        const xr = wr * tr - wi * ti;
                        const xi = wr * ti + wi * tr;
                        re[b] = re[a] - xr;
                        im[b] = im[a] - xi;
                        re[a] += xr;
                        im[a] += xi;
                    }
                }
            }
        }

        /// FFT inversa in-place, escalada por 1/N. O(N log N).
        pub fn inverse(re: []f64, im: []f64) void {
            std.debug.assert(re.len == N and im.len == N);
            for (im) |*v| v.* = -v.*;
            forward(re, im);
            const inv = 1.0 / @as(f64, @floatFromInt(N));
            for (re) |*v| v.* *= inv;
            for (im) |*v| v.* *= -inv;
        }

        /// FFT de una señal real de N muestras: el espectro completo queda en re/im.
        /// El llamante usa los N/2+1 bins reales (0..N/2). O(N log N).
        pub fn forwardReal(input: []const f64, re: []f64, im: []f64) void {
            std.debug.assert(input.len == N and re.len == N and im.len == N);
            @memset(re, 0);
            @memset(im, 0);
            @memcpy(re[0..N], input);
            forward(re, im);
        }

        fn bitReverse(re: []f64, im: []f64) void {
            var j: usize = 0;
            var i: usize = 1;
            while (i < N) : (i += 1) {
                var bit = N >> 1;
                while (j & bit != 0) {
                    j ^= bit;
                    bit >>= 1;
                }
                j ^= bit;
                if (i < j) {
                    std.mem.swap(f64, &re[i], &re[j]);
                    std.mem.swap(f64, &im[i], &im[j]);
                }
            }
        }
    };
}

test "la FFT coincide con la DFT ingenua" {
    const n = 64;
    var re: [n]f64 = undefined;
    var im: [n]f64 = undefined;
    var prng = std.Random.DefaultPrng.init(0x5eed);
    const rnd = prng.random();
    for (0..n) |i| {
        re[i] = rnd.float(f64) * 2.0 - 1.0;
        im[i] = 0;
    }
    const original = re;
    var cr = re;
    var ci = im;
    Fft(n).forward(&cr, &ci);
    for (0..n) |k| {
        var sr: f64 = 0;
        var si: f64 = 0;
        for (0..n) |j| {
            const ang = -2.0 * std.math.pi * @as(f64, @floatFromInt(k * j)) / @as(f64, @floatFromInt(n));
            sr += original[j] * std.math.cos(ang);
            si += original[j] * std.math.sin(ang);
        }
        try std.testing.expectApproxEqAbs(sr, cr[k], 1e-9);
        try std.testing.expectApproxEqAbs(si, ci[k], 1e-9);
    }
}

test "fft seguido de ifft es la identidad" {
    const n = 256;
    var re: [n]f64 = undefined;
    var im: [n]f64 = undefined;
    var prng = std.Random.DefaultPrng.init(7);
    const rnd = prng.random();
    for (0..n) |i| {
        re[i] = rnd.float(f64) * 2.0 - 1.0;
        im[i] = 0;
    }
    const original = re;
    Fft(n).forward(&re, &im);
    Fft(n).inverse(&re, &im);
    for (0..n) |i| {
        try std.testing.expectApproxEqAbs(original[i], re[i], 1e-12);
        try std.testing.expectApproxEqAbs(0.0, im[i], 1e-12);
    }
}

test "un tono puro cae en su bin" {
    const n = 512;
    const k_tone = 8;
    var re: [n]f64 = undefined;
    var im: [n]f64 = undefined;
    for (0..n) |i| {
        re[i] = std.math.cos(2.0 * std.math.pi * @as(f64, @floatFromInt(k_tone)) * @as(f64, @floatFromInt(i)) / @as(f64, @floatFromInt(n)));
        im[i] = 0;
    }
    Fft(n).forward(&re, &im);
    const mag = @sqrt(re[k_tone] * re[k_tone] + im[k_tone] * im[k_tone]);
    for (0..n) |k| {
        if (k == k_tone or k == n - k_tone) continue;
        const m = @sqrt(re[k] * re[k] + im[k] * im[k]);
        try std.testing.expect(m < mag * 1e-4);
    }
}
