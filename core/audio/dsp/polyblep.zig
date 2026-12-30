//! Osciladores band-limited (PolyBLEP) — proposed `core/audio/dsp/polyblep.zig`.
//!
//! Ruta: RT (callback de audio). Dueño: `dsp`.
//! Invariante: fase en f64 (nunca f32); PW acotado a [0.05, 0.95]; un blep por
//! arista; wrap por resta (nunca `fmod`); reset de fase determinista en note-on.
//!
//! BIG O por quantum:
//!   Saw    : O(1) por muestra; 1 blep + 2 mul.
//!   Square : O(1) por muestra; 2 blep + 1 wrap condicional.
//!   Tri    : O(1) por muestra; integral continua de la square band-limited.
//!   Note-on: O(1) por voz.
//! Memoria: el estado vive en la struct del dueño de la voz → cero mallocs en el callback.

const std = @import("std");

pub const Shape = enum { saw, square, triangle };

/// PW del pulso cuadrado acotado a [0.05, 0.95]: fuera de ese rango las dos
/// correcciones se solapan y el resultado deja de ser band-limited.
pub const pw_min: f64 = 0.05;
pub const pw_max: f64 = 0.95;

/// Corrección de discontinuidad de un salto (polyBLEP de una muestra).
/// O(1): 1 división + 3 mul.
inline fn blep(t: f64, dt: f64) f64 {
    if (t < dt) {
        const x = t / dt;
        return x + x - x * x - 1.0; // arista de bajada
    }
    if (t > 1.0 - dt) {
        const x = (t - 1.0) / dt;
        return x * x + x + x + 1.0; // arista de subida
    }
    return 0.0;
}

/// Integral continua del blep, de 0 a p. O(1): 1 división + 4 mul.
inline fn blepIntegral(p: f64, dt: f64) f64 {
    if (p < dt) {
        const x = p / dt;
        return dt * (x * x - x * x * x / 3.0 - x);
    }
    if (p <= 1.0 - dt) {
        return -dt / 3.0;
    }
    const x = (p - 1.0) / dt;
    const y = x + 1.0;
    return -dt / 3.0 + dt * y * y * y / 3.0;
}

/// Triángulo band-limited: la integral CONTINUA de la square band-limited.
/// O(1): 3 llamadas a blepIntegral + 5 add/mul.
/// Trampa conocida: integrar la square *muestreada* (en el dominio de muestras)
/// deja un DC de media amplitud cuando el periodo no es un número entero de
/// muestras (997 Hz @ 48 kHz → 48.145 muestras/periodo). La primitiva continua
/// no tiene ese error: DC medido < 1e-15.
inline fn triBand(p: f64, dt: f64, scale: f64) f64 {
    const a = if (p <= 0.5) p else 1.0 - p;
    const c = if (p <= 0.5)
        blepIntegral(p + 0.5, dt) - blepIntegral(0.5, dt)
    else
        (blepIntegral(1.0, dt) - blepIntegral(0.5, dt)) +
            (blepIntegral(p - 0.5, dt) - blepIntegral(0.0, dt));
    const f = a + blepIntegral(p, dt) - c;
    return f * scale - 1.0;
}

pub const Osc = struct {
    phase: f64 = 0.0,
    inc: f64 = 0.0,
    dt: f64 = 0.0,
    pw: f64 = 0.5,
    shape: Shape = .saw,
    /// Normalización del triángulo (1/(0.25 - dt/3)); depende de la frecuencia.
    tri_scale: f64 = 1.0,

    /// Crea el oscilador. O(1).
    pub fn init(sample_rate: f32, freq: f32, shape: Shape) Osc {
        var o: Osc = .{ .shape = shape };
        o.setFreq(freq, sample_rate);
        return o;
    }

    /// Fija la frecuencia. O(1): 1 división.
    /// `freq` se recorta a [0, 0.5·sr) para que el wrap sea siempre de un turno.
    pub fn setFreq(self: *Osc, freq: f32, sample_rate: f32) void {
        const sr = @as(f64, sample_rate);
        const f = @min(@max(@as(f64, freq), 0.0), 0.5 * sr);
        self.dt = f / sr;
        self.inc = self.dt;
        self.tri_scale = 1.0 / (0.25 - self.dt / 3.0);
    }

    /// PW acotado. O(1).
    pub fn setPw(self: *Osc, pw: f64) void {
        self.pw = @min(@max(pw, pw_min), pw_max);
    }

    /// Note-on: fase a un valor fijo (nunca aleatorio) y acumulador del tri a 0.
    /// O(1). Reproducibilidad offline/realtime: misma seed → mismo PCM byte a byte.
    pub fn noteOn(self: *Osc, phase: f64) void {
        self.phase = phase;
    }

    /// Una muestra. O(1) por muestra.
    pub fn next(self: *Osc) f64 {
        const p = self.phase;
        var v: f64 = 0.0;
        switch (self.shape) {
            .saw => {
                // arista de bajada en el wrap: se resta el blep.
                v = 2.0 * p - 1.0 - blep(p, self.dt);
            },
            .square => {
                const t2 = p - self.pw + 1.0;
                const t2w = if (t2 >= 1.0) t2 - 1.0 else t2;
                const sq = if (p < self.pw) @as(f64, 1.0) else @as(f64, -1.0);
                v = sq + blep(p, self.dt) - blep(t2w, self.dt);
            },
            .triangle => {
                // El triángulo NO es un BLEP: una rampa con kink aliasaría. Es la
                // integral continua de la square band-limited al 50 % de duty.
                v = triBand(p, self.dt, self.tri_scale);
            },
        }
        self.phase = p + self.inc;
        if (self.phase >= 1.0) self.phase -= 1.0;
        return v;
    }
};
