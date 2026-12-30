//! Filtro SVF (TPT) — proposed `core/audio/dsp/svf.zig`.
//!
//! Ruta: RT (callback de audio). Dueño: `dsp`.
//! Invariante: TPT (sin realimentación → estable con coeficientes variables);
//!              `fc ≤ 0.45·sr`; `Q ∈ [0.5, 30]`; smoothing en el dominio `g`;
//!              `tan()` sólo una vez por bloque.
//!
//! BIG O por quantum:
//!   Coeficientes por bloque  : O(1) por bloque; 1 tan() + 1 div por bloque.
//!   Coeficientes por muestra : O(1) por muestra; 1 rcp + 1 paso de Newton.
//!   Procesado                 : O(1) por muestra; 2 estados, 6 mul + 4 add.
//!   Barrido fc×Q (offline)   : O(N) por punto del grid.
//! Memoria: el estado vive en la struct del dueño → cero mallocs en el callback.

const std = @import("std");

pub const Mode = enum { lowpass, bandpass, highpass };

/// Dónde se recalculan los coeficientes y dónde se suaviza el cutoff.
pub const Smoothing = enum {
    /// `g` y `k` se suavizan a ritmo de bloque; los coeficientes se recalculan
    /// una vez por bloque. Es la vía barata: el barrido de cutoff se oye por bloque.
    block,
    /// `g` se interpola muestra a muestra dentro del bloque (sin zipper) y `a1`
    /// se recalcula por muestra con rcp + un paso de Newton-Raphson.
    per_sample,
};

pub const Svf = struct {
    // estado TPT
    ic1eq: f64 = 0.0,
    ic2eq: f64 = 0.0,

    // coeficientes vigentes
    g: f64 = 0.0,
    k: f64 = 2.0,
    a1: f64 = 0.0,
    a2: f64 = 0.0,
    a3: f64 = 0.0,

    // objetivos y ramp
    g_target: f64 = 0.0,
    k_target: f64 = 2.0,
    inc_g: f64 = 0.0,
    inc_k: f64 = 0.0,

    mode: Mode = .lowpass,
    smoothing: Smoothing = .per_sample,
    sample_rate: f64 = 48000.0,

    /// Un-pole de suavizado a ritmo de bloque (constante propia del bloque).
    block_coeff: f64 = 0.4,
    cached_frames: u32 = 0,
    /// Frecuencia del suavizado de cutoff, en Hz (control).
    smoothing_hz: f64 = 50.0,
    /// Último cutoff solicitado, en Hz (lectura del hilo de control / meter).
    cutoff_hz: f64 = 1000.0,
    /// Último Q solicitado (lectura del hilo de control / meter).
    q_value: f64 = 0.7071067811865476,

    pub fn init(sample_rate: f32, mode: Mode, smoothing: Smoothing) Svf {
        var s: Svf = .{
            .mode = mode,
            .smoothing = smoothing,
            .sample_rate = @as(f64, sample_rate),
        };
        s.setCutoff(1000.0, 0.7071067811865476);
        // El filtro arranca YA en su objetivo: si g empieza en 0, el primer bloque
        // barre el cutoff desde cero (click audible al abrir la voz).
        s.g = s.g_target;
        s.k = s.k_target;
        s.updateCoeffs();
        return s;
    }

    /// Cutoff y Q con clamps. O(1) — llama a `tan()` una vez (tarea de control).
    /// `fc ≤ 0.45·sr` y `Q ∈ [0.5, 30]`: sin clamp, Q alto con cutoff modulada
    /// fabrica picos y auto-oscilación.
    pub fn setCutoff(self: *Svf, fc: f32, q: f32) void {
        const sr = self.sample_rate;
        const f = @min(@max(@as(f64, fc), 1.0), 0.45 * sr);
        const qq = @min(@max(@as(f64, q), 0.5), 30.0);
        self.cutoff_hz = f;
        self.q_value = qq;
        self.g_target = @tan(std.math.pi * f / sr);
        self.k_target = 1.0 / qq;
    }

    /// Suavizado a ritmo de bloque. O(1) por bloque.
    pub fn setSmoothingHz(self: *Svf, hz: f64) void {
        self.smoothing_hz = hz;
        self.cached_frames = 0; // fuerza el recálculo del coeficiente
    }

    /// Fija el estado en el objetivo sin rampa. O(1).
    /// Para el hilo de control (o para un golden reproducible): un filtro recién
    /// creado con `setCutoff` barrería del cutoff por defecto al pedido durante
    /// el primer bloque. En RT sólo se usa con la voz muda.
    pub fn snapToTarget(self: *Svf) void {
        self.g = self.g_target;
        self.k = self.k_target;
        self.inc_g = 0.0;
        self.inc_k = 0.0;
        self.updateCoeffs();
    }

    /// Prepara el bloque: suavizado y coeficientes. O(1) por bloque.
    /// En `.block` el coeficiente se recalcula una vez (1 división); en `.per_sample`
    /// se prepara el ramp de `g`/`k` y el coeficiente se recalcula por muestra.
    pub fn prepareBlock(self: *Svf, frames: u32) void {
        const n = @as(f64, @floatFromInt(@max(frames, 1)));
        if (self.cached_frames != frames) {
            self.cached_frames = frames;
            // un-pole a ritmo de bloque con frecuencia de suavizado en Hz
            self.block_coeff = @exp(-2.0 * std.math.pi * self.smoothing_hz * n / self.sample_rate);
        }
        switch (self.smoothing) {
            .block => {
                self.g += (self.g_target - self.g) * (1.0 - self.block_coeff);
                self.k += (self.k_target - self.k) * (1.0 - self.block_coeff);
                self.updateCoeffs();
            },
            .per_sample => {
                self.inc_g = (self.g_target - self.g) / n;
                self.inc_k = (self.k_target - self.k) / n;
                self.updateCoeffs();
            },
        }
    }

    /// Recalcula a1/a2/a3 desde el estado actual de g y k. O(1): 1 división.
    fn updateCoeffs(self: *Svf) void {
        const d = 1.0 + self.g * (self.g + self.k);
        const a1 = 1.0 / d;
        self.a1 = a1;
        self.a2 = self.g * a1;
        self.a3 = self.g * self.a2;
    }

    /// Una muestra. O(1): 2 estados, 6 mul + 4 add.
    pub fn process(self: *Svf, x: f64) f64 {
        if (self.smoothing == .per_sample) {
            self.g += self.inc_g;
            self.k += self.inc_k;
            @setFloatMode(.optimized);
            const d = 1.0 + self.g * (self.g + self.k);
            var inv = 1.0 / d; // rcp (aproximada en ReleaseFast)
            inv = inv * (2.0 - d * inv); // un paso de Newton-Raphson
            self.a1 = inv;
            self.a2 = self.g * inv;
            self.a3 = self.g * self.a2;
        }
        const v3 = x - self.ic2eq;
        const v1 = self.a1 * self.ic1eq + self.a2 * v3;
        const v2 = self.ic2eq + self.a2 * self.ic1eq + self.a3 * v3;
        self.ic1eq = 2.0 * v1 - self.ic1eq;
        self.ic2eq = 2.0 * v2 - self.ic2eq;
        return switch (self.mode) {
            .lowpass => v2,
            .bandpass => v1,
            .highpass => x - self.k * v1 - v2,
        };
    }
};
