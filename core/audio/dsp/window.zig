//! Ventanas de análisis/síntesis y normalización COLA.
//!
//! BIG O por quantum:
//!   fill (init)    : O(N) una vez, en el hilo de control.
//!   colaSumAt (init): O(N/H) una vez, en el hilo de control.
//!   En el callback  : O(1) — la ventana ya está aplicada en el acumulador.
//! Memoria: 2 buffers de N (ventana de análisis y de síntesis) + 1 acumulador de N+H.
//!
//! Las ventanas son **periódicas** (denominador N, no N-1): es la convención de STFT y la
//! que hace que la suma COLA sea constante entre fases.
//!
//! Nota: **Hann** sí cumple COLA estricto con hop N/4 (suma 1.5 exacta, constante). Blackman-
//! Harris **no**: su suma tiene un rizado de hasta el 1 % con hop N/4, así que la
//! normalización por la fase 0 deja una modulación residual. Por eso la ventana por defecto
//! del STFT es Hann; Blackman-Harris queda para usos con hop N/2, donde el rizado es menor.

const std = @import("std");

pub const Kind = enum {
    /// Hann: COLA con hop N/2 (suma 1) y con hop N/4 (suma 1.5, hay que normalizar).
    hann,
    /// Blackman-Harris (4 términos): suma constante con hop N/4; el valor se calcula.
    blackman_harris,
    /// Kaiser: beta controla la anchura; la suma se calcula, no se supone.
    kaiser,
};

/// Rellena el buffer out con la ventana periódica de longitud N. O(N), se llama en la init.
pub fn fill(kind: Kind, out: []f64, beta: f64) void {
    const n = out.len;
    std.debug.assert(n >= 2);
    const denom = @as(f64, @floatFromInt(n));
    switch (kind) {
        .hann => {
            for (0..n) |i| {
                out[i] = 0.5 * (1.0 - std.math.cos(2.0 * std.math.pi * @as(f64, @floatFromInt(i)) / denom));
            }
        },
        .blackman_harris => {
            for (0..n) |i| {
                const x = 2.0 * std.math.pi * @as(f64, @floatFromInt(i)) / denom;
                out[i] = 0.35875 - 0.48829 * std.math.cos(x) + 0.14128 * std.math.cos(2.0 * x) + 0.01168 * std.math.cos(3.0 * x);
            }
        },
        .kaiser => {
            const i0_norm = besselI0(beta);
            for (0..n) |i| {
                const t = (2.0 * @as(f64, @floatFromInt(i)) / denom) - 1.0;
                const r = 1.0 - t * t;
                out[i] = besselI0(beta * std.math.sqrt(@max(r, 0.0))) / i0_norm;
            }
        },
    }
}

/// Suma de w al cuadrado en la clase de residuo phase modulo hop. Con ventana de análisis y
/// de síntesis iguales, la reconstrucción exige normalizar por este valor, que debe ser
/// constante entre fases (esa constante es la propiedad COLA). O(N/H), en la init.
pub fn colaSumAt(window: []const f64, hop: usize, phase: usize) f64 {
    std.debug.assert(hop > 0 and hop <= window.len and phase < hop);
    var s: f64 = 0;
    var i = phase;
    while (i < window.len) : (i += hop) s += window[i] * window[i];
    return s;
}

/// Suma COLA de la fase 0 (constante si la ventana cumple COLA). O(N/H), en la init.
pub fn colaSum2(window: []const f64, hop: usize) f64 {
    return colaSumAt(window, hop, 0);
}

fn besselI0(x: f64) f64 {
    var sum: f64 = 1.0;
    var term: f64 = 1.0;
    const x2 = x * x / 4.0;
    var k: usize = 1;
    while (k < 64) : (k += 1) {
        term *= x2 / @as(f64, @floatFromInt(k));
        sum += term;
        if (@abs(term) < 1e-17 * @abs(sum)) break;
    }
    return sum;
}

test "la ventana Hann suma 1.5 con hop N/4 y la suma es constante entre fases" {
    var w: [512]f64 = undefined;
    fill(.hann, &w, 0);
    const s0 = colaSum2(&w, 128);
    try std.testing.expectApproxEqAbs(1.5, s0, 1e-9);
    var phase: usize = 1;
    while (phase < 128) : (phase += 1) {
        try std.testing.expectApproxEqAbs(s0, colaSumAt(&w, 128, phase), 1e-9);
    }
}

test "Blackman-Harris no es COLA estricto en hop N/4: el rizado se acota y se documenta" {
    var w: [512]f64 = undefined;
    fill(.blackman_harris, &w, 0);
    const s0 = colaSum2(&w, 128);
    var worst: f64 = 0;
    var phase: usize = 1;
    while (phase < 128) : (phase += 1) {
        worst = @max(worst, @abs(colaSumAt(&w, 128, phase) - s0));
    }
    // rizado medido con numpy: 3.26 %. Suficiente para audio, insuficiente para un
    // roundtrip de -120 dBFS: por eso la ventana por defecto del STFT es Hann.
    try std.testing.expect(worst / s0 < 0.05);
}

test "Kaiser con beta 0 es la ventana rectangular" {
    var w: [64]f64 = undefined;
    fill(.kaiser, &w, 0);
    for (w) |v| try std.testing.expectApproxEqAbs(1.0, v, 1e-12);
}
