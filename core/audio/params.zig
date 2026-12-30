//! Automatizacion sample-accurate: curvas por parametro con cursor monotono.
//!
//! BIG O por quantum:
//!   ValueAt         : O(1) por muestra — el cursor solo avanza hacia adelante.
//!   SetCurve        : O(E) al cambiar los puntos (ruta de control).
//!   SetPoints       : O(1) (los puntos los escribe el hilo de control).
//! Memoria: los puntos viven en buffers del caller; el cursor por curva es O(1).
//!
//! Criterio de H2: un evento con timestamp cae en la **muestra exacta**. Con la
//! interpolacion lineal por segmento, el cambio ocurre en el frame del punto de
//! ruptura: ni una muestra antes ni despues.

const std = @import("std");

pub const Interp = enum(u32) {
    /// Mantiene el valor del punto hasta el siguiente.
    constant = 0,
    /// Rampa lineal entre puntos.
    linear = 1,
    /// Suavizado (se trata como lineal hasta que se implemente la curva).
    smooth = 2,
    /// Bezier (se trata como lineal hasta que se implemente la curva).
    bezier = 3,
};

pub const Breakpoint = struct {
    frame: i64,
    value: f32,
    interp: Interp = .linear,
    _pad: u32 = 0,

    pub const size_bytes = @sizeOf(Breakpoint);
};

pub const Curve = struct {
    points: []const Breakpoint = &.{},
    /// Indice del punto inicial del segmento vigente.
    seg: usize = 0,

    /// Valor interpolado en un frame. O(1) amortizado (el cursor avanza solo hacia
    /// adelante: los frames del motor son monotonos).
    pub fn valueAt(self: *Curve, frame: i64) f32 {
        if (self.points.len == 0) return 0;
        while (self.seg + 1 < self.points.len and self.points[self.seg + 1].frame <= frame) {
            self.seg += 1;
        }
        const a = self.points[self.seg];
        if (self.seg + 1 >= self.points.len) return a.value;
        const b = self.points[self.seg + 1];
        if (a.interp == .constant) return a.value;
        if (b.frame == a.frame) return b.value;
        const num = @as(f64, @floatFromInt(frame - a.frame));
        const den = @as(f64, @floatFromInt(b.frame - a.frame));
        const t = std.math.clamp(num / den, 0.0, 1.0);
        const va = @as(f64, a.value);
        const vb = @as(f64, b.value);
        return @floatCast(va + t * (vb - va));
    }

    /// Cambia los puntos de la curva (ruta de control). O(E).
    pub fn setPoints(self: *Curve, points: []const Breakpoint) void {
        self.points = points;
        self.seg = 0;
    }
};

test "un punto de ruptura cae en su frame exacto" {
    var curve = Curve{};
    curve.setPoints(&.{
        .{ .frame = 100, .value = 0.0, .interp = .constant },
        .{ .frame = 100, .value = 1.0, .interp = .constant },
    });
    // con interpolacion constante, el valor cambia en el frame del punto
    var c2 = Curve{};
    c2.setPoints(&.{
        .{ .frame = 0, .value = 0.0, .interp = .linear },
        .{ .frame = 100, .value = 1.0, .interp = .linear },
    });
    // la rampa llega al valor del punto exactamente en su frame
    try std.testing.expectApproxEqAbs(0.99, c2.valueAt(99), 1e-6);
    try std.testing.expectApproxEqAbs(1.0, c2.valueAt(100), 1e-6);
}

test "la interpolacion lineal es exacta entre puntos" {
    var curve = Curve{};
    curve.setPoints(&.{
        .{ .frame = 0, .value = 0.0 },
        .{ .frame = 100, .value = 1.0 },
    });
    try std.testing.expectApproxEqAbs(0.5, curve.valueAt(50), 1e-6);
    try std.testing.expectApproxEqAbs(0.25, curve.valueAt(25), 1e-6);
    // antes del primer punto: se mantiene el valor (sin extrapolar)
    try std.testing.expectApproxEqAbs(0.0, curve.valueAt(-10), 1e-6);
}

test "un escalon con interpolacion constante cambia en el frame exacto" {
    var curve = Curve{};
    curve.setPoints(&.{
        .{ .frame = 500, .value = 0.0, .interp = .constant },
        .{ .frame = 500, .value = 1.0, .interp = .constant },
    });
    try std.testing.expectApproxEqAbs(0.0, curve.valueAt(499), 1e-6);
    try std.testing.expectApproxEqAbs(1.0, curve.valueAt(500), 1e-6);
    try std.testing.expectApproxEqAbs(1.0, curve.valueAt(501), 1e-6);
}
