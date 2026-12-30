//! Nodos de ruido para el generador de texturas.
//! Usa FastNoiseLite (binding Zig del engine).

const fastnoise = @import("../noise/fastnoise.zig");

/// Parámetros comunes de un nodo de ruido (API estable para el generador).
pub const NoiseParams = struct {
    seed: u64 = 0,
    frequency: f32 = 0.01,
    octaves: u32 = 4,
    lacunarity: f32 = 2.0,
    gain: f32 = 0.5,
    /// Tipo de ruido base. Por defecto OpenSimplex2 (simplex).
    noise_type: fastnoise.NoiseType = .simplex,
};

/// Construye un generador FastNoiseLite configurado.
///
/// Zig 0.16: `@truncate` solo acepta operandos con signo, asi que el u64 del
/// parametro se estrecha a u32 explicitamente y se reinterpreta como i32
/// (mismo resultado bit a bit que el truncado original).
fn makeNoise(params: NoiseParams) fastnoise.Noise(f32) {
    return .{
        .seed = @bitCast(@as(u32, @intCast(params.seed & 0xFFFF_FFFF))),
        .frequency = params.frequency,
        .noise_type = params.noise_type,
        .fractal_type = .fbm,
        .octaves = params.octaves,
        .lacunarity = params.lacunarity,
        .gain = params.gain,
    };
}

/// FBM 2D – valor en aproximadamente [-1, 1].
pub fn fbm2(x: f32, y: f32, params: NoiseParams) f32 {
    const noise = makeNoise(params);
    return noise.genNoise2D(x, y);
}

/// Valor normalizado a [0, 1].
pub fn to01(v: f32) f32 {
    return (v + 1.0) * 0.5;
}

/// Perlin puro (sin fractal) – útil para detalles finos.
pub fn perlin2(x: f32, y: f32, seed: u64, frequency: f32) f32 {
    const noise = fastnoise.Noise(f32){
        .seed = @bitCast(@as(u32, @intCast(seed & 0xFFFF_FFFF))),
        .frequency = frequency,
        .noise_type = .perlin,
        .fractal_type = .none,
    };
    return noise.genNoise2D(x, y);
}
