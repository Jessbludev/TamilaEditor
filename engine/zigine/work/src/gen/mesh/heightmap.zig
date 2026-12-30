//! Heightmap → Mesh (MCP-Material)
//!
//! Genera un heightmap con FastNoiseLite y lo convierte en un Mesh
//! compatible con scene.Mesh (Vertex: position, normal, uv, color).

const std = @import("std");
const nodes = @import("../texture/nodes.zig");
const mesh_mod = @import("../../scene/mesh.zig");
const aabb_mod = @import("../../math/aabb.zig");
const vec = @import("../../math/vec.zig");

pub const Vertex = mesh_mod.Vertex;
pub const Mesh = mesh_mod.Mesh;
pub const AABB = aabb_mod.AABB;

pub const HeightmapConfig = struct {
    /// Resolución del grid (vértices por lado). Mesh tendrá resolution² vértices.
    resolution: u32 = 64,
    /// Escala en mundo XZ (ancho total del terreno).
    size: f32 = 32.0,
    /// Escala vertical (altura máxima).
    height_scale: f32 = 8.0,
    seed: u64 = 42,
    frequency: f32 = 0.03,
    octaves: u32 = 5,
    lacunarity: f32 = 2.0,
    gain: f32 = 0.5,
};

/// Genera solo el heightmap (valores en [0, 1]).
pub fn generateHeightmap(allocator: std.mem.Allocator, cfg: HeightmapConfig) ![]f32 {
    const res = cfg.resolution;
    const count = res * res;
    var heights = try allocator.alloc(f32, count);
    errdefer allocator.free(heights);

    const params = nodes.NoiseParams{
        .seed = cfg.seed,
        .frequency = cfg.frequency,
        .octaves = cfg.octaves,
        .lacunarity = cfg.lacunarity,
        .gain = cfg.gain,
    };

    var y: u32 = 0;
    while (y < res) : (y += 1) {
        var x: u32 = 0;
        while (x < res) : (x += 1) {
            const fx: f32 = @floatFromInt(x);
            const fy: f32 = @floatFromInt(y);
            const n = nodes.fbm2(fx, fy, params);
            heights[y * res + x] = nodes.to01(n);
        }
    }
    return heights;
}

/// Construye un Mesh a partir de un heightmap ya generado.
pub fn meshFromHeightmap(
    allocator: std.mem.Allocator,
    heights: []const f32,
    cfg: HeightmapConfig,
) !Mesh {
    const res = cfg.resolution;
    if (heights.len != res * res) return error.HeightmapSizeMismatch;
    if (res < 2) return error.ResolutionTooSmall;

    const vert_count = res * res;
    const quad_count = (res - 1) * (res - 1);
    const index_count = quad_count * 6;

    var vertices = try allocator.alloc(Vertex, vert_count);
    errdefer allocator.free(vertices);
    var indices = try allocator.alloc(u32, index_count);
    errdefer allocator.free(indices);

    const step = cfg.size / @as(f32, @floatFromInt(res - 1));
    const half = cfg.size * 0.5;

    // Vértices + UV + color (altura → color simple)
    var yi: u32 = 0;
    while (yi < res) : (yi += 1) {
        var xi: u32 = 0;
        while (xi < res) : (xi += 1) {
            const h = heights[yi * res + xi];
            const px = -half + @as(f32, @floatFromInt(xi)) * step;
            const pz = -half + @as(f32, @floatFromInt(yi)) * step;
            const py = h * cfg.height_scale;

            const u = @as(f32, @floatFromInt(xi)) / @as(f32, @floatFromInt(res - 1));
            const v = @as(f32, @floatFromInt(yi)) / @as(f32, @floatFromInt(res - 1));

            // Color por altura (tierra → hierba → roca)
            var r: f32 = 0.3;
            var g: f32 = 0.5;
            var b: f32 = 0.2;
            if (h < 0.35) {
                r = 0.2; g = 0.25; b = 0.4;
            } else if (h > 0.7) {
                r = 0.7; g = 0.7; b = 0.75;
            }

            vertices[yi * res + xi] = .{
                .position = .{ px, py, pz },
                .normal = .{ 0, 1, 0 }, // se recalcula abajo
                .uv = .{ u, v },
                .color = .{ r, g, b, 1 },
            };
        }
    }

    // Índices (2 triángulos por quad, CCW)
    var idx: usize = 0;
    yi = 0;
    while (yi < res - 1) : (yi += 1) {
        var xi: u32 = 0;
        while (xi < res - 1) : (xi += 1) {
            const base_i = yi * res + xi;
            const right_i = base_i + 1;
            const down_i = base_i + res;
            const diag_i = down_i + 1;
            indices[idx + 0] = base_i;
            indices[idx + 1] = down_i;
            indices[idx + 2] = right_i;
            indices[idx + 3] = right_i;
            indices[idx + 4] = down_i;
            indices[idx + 5] = diag_i;
            idx += 6;
        }
    }

    // Normales por promedio de caras adyacentes
    computeNormals(vertices, indices);

    // Bounds
    var min_p = vec.vec3(std.math.floatMax(f32), std.math.floatMax(f32), std.math.floatMax(f32));
    var max_p = vec.vec3(-std.math.floatMax(f32), -std.math.floatMax(f32), -std.math.floatMax(f32));
    for (vertices) |vert| {
        const p = vec.vec3(vert.position[0], vert.position[1], vert.position[2]);
        min_p = @min(min_p, p);
        max_p = @max(max_p, p);
    }

    return .{
        .vertices = vertices,
        .indices = indices,
        .bounds = AABB.fromMinMax(min_p, max_p),
        .name = "heightmap",
        .allocator = allocator,
    };
}

/// Genera heightmap + mesh en un solo paso.
pub fn generateTerrainMesh(allocator: std.mem.Allocator, cfg: HeightmapConfig) !Mesh {
    const heights = try generateHeightmap(allocator, cfg);
    defer allocator.free(heights);
    return meshFromHeightmap(allocator, heights, cfg);
}

fn computeNormals(vertices: []Vertex, indices: []const u32) void {
    // Reset
    for (vertices) |*v| {
        v.normal = .{ 0, 0, 0 };
    }

    var i: usize = 0;
    while (i + 2 < indices.len) : (i += 3) {
        const src_i = indices[i];
        const src_j = indices[i + 1];
        const src_k = indices[i + 2];
        const p0 = vertices[src_i].position;
        const p1 = vertices[src_j].position;
        const p2 = vertices[src_k].position;

        const e1 = .{ p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2] };
        const e2 = .{ p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2] };
        // cross
        const cx = e1[1] * e2[2] - e1[2] * e2[1];
        const cy = e1[2] * e2[0] - e1[0] * e2[2];
        const cz = e1[0] * e2[1] - e1[1] * e2[0];

        vertices[src_i].normal[0] += cx;
        vertices[src_i].normal[1] += cy;
        vertices[src_i].normal[2] += cz;
        vertices[src_j].normal[0] += cx;
        vertices[src_j].normal[1] += cy;
        vertices[src_j].normal[2] += cz;
        vertices[src_k].normal[0] += cx;
        vertices[src_k].normal[1] += cy;
        vertices[src_k].normal[2] += cz;
    }

    for (vertices) |*v| {
        const nx = v.normal[0];
        const ny = v.normal[1];
        const nz = v.normal[2];
        const len = @sqrt(nx * nx + ny * ny + nz * nz);
        if (len > 1e-8) {
            v.normal[0] = nx / len;
            v.normal[1] = ny / len;
            v.normal[2] = nz / len;
        } else {
            v.normal = .{ 0, 1, 0 };
        }
    }
}

/// Exporta mesh a OBJ simple (para validación sin glTF todavía).
pub fn writeObj(io: std.Io, path: []const u8, mesh: *const Mesh) !void {
    const file = try std.Io.Dir.cwd().createFile(io, path, .{});
    defer file.close(io);
    var buf: [256]u8 = undefined;
    var off: u64 = 0;

    const head = "# zigine heightmap mesh\n";
    try file.writePositionalAll(io, head, off);
    off += head.len;
    for (mesh.vertices) |v| {
        const line = try std.fmt.bufPrint(&buf, "v {d:.6} {d:.6} {d:.6}\n", .{ v.position[0], v.position[1], v.position[2] });
        try file.writePositionalAll(io, line, off);
        off += line.len;
    }
    for (mesh.vertices) |v| {
        const line = try std.fmt.bufPrint(&buf, "vn {d:.6} {d:.6} {d:.6}\n", .{ v.normal[0], v.normal[1], v.normal[2] });
        try file.writePositionalAll(io, line, off);
        off += line.len;
    }
    for (mesh.vertices) |v| {
        const line = try std.fmt.bufPrint(&buf, "vt {d:.6} {d:.6}\n", .{ v.uv[0], v.uv[1] });
        try file.writePositionalAll(io, line, off);
        off += line.len;
    }
    // OBJ is 1-indexed
    var i: usize = 0;
    while (i + 2 < mesh.indices.len) : (i += 3) {
        const a = mesh.indices[i] + 1;
        const b = mesh.indices[i + 1] + 1;
        const c = mesh.indices[i + 2] + 1;
        const line = try std.fmt.bufPrint(&buf, "f {d}/{d}/{d} {d}/{d}/{d} {d}/{d}/{d}\n", .{ a, a, a, b, b, b, c, c, c });
        try file.writePositionalAll(io, line, off);
        off += line.len;
    }
}
