//! Exportador glTF 2.0 mínimo (escritura pura Zig).
//! Soporta:
//!   - Mesh con POSITION, NORMAL, TEXCOORD_0, COLOR_0
//!   - Índices u32
//!   - Material PBR simple (baseColorFactor)
//!   - Texturas opcionales (albedo path → image + texture + material)
//! Formatos: .glb (binario único) y .gltf + .bin

const std = @import("std");
const mesh_mod = @import("../../scene/mesh.zig");

pub const Mesh = mesh_mod.Mesh;
pub const Vertex = mesh_mod.Vertex;

pub const ExportOptions = struct {
    /// Nombre del mesh en el glTF.
    mesh_name: []const u8 = "mesh",
    /// Material base color (RGBA linear).
    base_color: [4]f32 = .{ 1, 1, 1, 1 },
    /// Ruta relativa a albedo (si se aporta, se referencia en el material).
    albedo_uri: ?[]const u8 = null,
    /// Ruta relativa a normal map.
    normal_uri: ?[]const u8 = null,
    metallic: f32 = 0.0,
    roughness: f32 = 0.8,
};

/// Escribe un archivo .glb (JSON + BIN embebidos).
pub fn writeGlb(io: std.Io, path: []const u8, mesh: *const Mesh, opts: ExportOptions) !void {
    var gpa = std.heap.page_allocator;
    const bin = try buildBinBuffer(gpa, mesh);
    defer gpa.free(bin);

    const json = try buildJson(gpa, mesh, opts, true, bin.len);
    defer gpa.free(json);

    // Alinear JSON a 4 bytes con espacios
    const json_pad = (4 - (json.len % 4)) % 4;
    const bin_pad = (4 - (bin.len % 4)) % 4;

    const json_chunk_len = json.len + json_pad;
    const bin_chunk_len = bin.len + bin_pad;
    const total = 12 + 8 + json_chunk_len + 8 + bin_chunk_len;

    const file = try std.Io.Dir.cwd().createFile(io, path, .{});
    defer file.close(io);
    var off: u64 = 0;

    // Header
    try writeU32(io, file, &off, 0x46546C67); // glTF
    try writeU32(io, file, &off, 2); // version
    try writeU32(io, file, &off, @intCast(total));

    // JSON chunk
    try writeU32(io, file, &off, @intCast(json_chunk_len));
    try writeU32(io, file, &off, 0x4E4F534A); // JSON
    try file.writePositionalAll(io, json, off);
    off += json.len;
    if (json_pad > 0) {
        const pad = "    "[0..json_pad];
        try file.writePositionalAll(io, pad, off);
        off += json_pad;
    }

    // BIN chunk
    try writeU32(io, file, &off, @intCast(bin_chunk_len));
    try writeU32(io, file, &off, 0x004E4942); // BIN\0
    try file.writePositionalAll(io, bin, off);
    off += bin.len;
    if (bin_pad > 0) {
        const zeros = [_]u8{ 0, 0, 0, 0 };
        try file.writePositionalAll(io, zeros[0..bin_pad], off);
        off += bin_pad;
    }
}

/// Escribe .gltf (JSON) + .bin externo.
pub fn writeGltf(io: std.Io, gltf_path: []const u8, mesh: *const Mesh, opts: ExportOptions) !void {
    var gpa = std.heap.page_allocator;
    const bin = try buildBinBuffer(gpa, mesh);
    defer gpa.free(bin);

    const bin_name = try std.fmt.allocPrint(gpa, "{s}.bin", .{std.fs.path.stem(gltf_path)});
    defer gpa.free(bin_name);

    // bin path next to gltf
    const bin_path = try std.fmt.allocPrint(gpa, "{s}.bin", .{gltf_path[0 .. gltf_path.len - std.fs.path.extension(gltf_path).len]});
    defer gpa.free(bin_path);

    // Prefer basename for URI inside JSON
    const bin_uri = std.fs.path.basename(bin_path);

    const json = try buildJsonWithUri(gpa, mesh, opts, bin_uri, bin.len);
    defer gpa.free(json);

    if (std.fs.path.dirname(gltf_path)) |dir| {
        try std.Io.Dir.cwd().createDirPath(io, dir);
    }
    try std.Io.Dir.cwd().writeFile(io, .{ .sub_path = gltf_path, .data = json });
    try std.Io.Dir.cwd().writeFile(io, .{ .sub_path = bin_path, .data = bin });
}

fn writeU32(io: std.Io, file: std.Io.File, off: *u64, v: u32) !void {
    var buf: [4]u8 = undefined;
    std.mem.writeInt(u32, &buf, v, .little);
    try file.writePositionalAll(io, &buf, off.*);
    off.* += 4;
}

/// Layout del BIN:
///   [positions f32*3][normals f32*3][uvs f32*2][colors f32*4][indices u32]
fn buildBinBuffer(allocator: std.mem.Allocator, mesh: *const Mesh) ![]u8 {
    const n = mesh.vertices.len;
    const pos_size = n * 3 * 4;
    const nrm_size = n * 3 * 4;
    const uv_size = n * 2 * 4;
    const col_size = n * 4 * 4;
    const idx_size = mesh.indices.len * 4;
    const total = pos_size + nrm_size + uv_size + col_size + idx_size;

    var buf = try allocator.alloc(u8, total);
    var off: usize = 0;

    // positions
    for (mesh.vertices) |v| {
        writeF32(buf[off..], v.position[0]);
        off += 4;
        writeF32(buf[off..], v.position[1]);
        off += 4;
        writeF32(buf[off..], v.position[2]);
        off += 4;
    }
    // normals
    for (mesh.vertices) |v| {
        writeF32(buf[off..], v.normal[0]);
        off += 4;
        writeF32(buf[off..], v.normal[1]);
        off += 4;
        writeF32(buf[off..], v.normal[2]);
        off += 4;
    }
    // uvs
    for (mesh.vertices) |v| {
        writeF32(buf[off..], v.uv[0]);
        off += 4;
        writeF32(buf[off..], v.uv[1]);
        off += 4;
    }
    // colors
    for (mesh.vertices) |v| {
        writeF32(buf[off..], v.color[0]);
        off += 4;
        writeF32(buf[off..], v.color[1]);
        off += 4;
        writeF32(buf[off..], v.color[2]);
        off += 4;
        writeF32(buf[off..], v.color[3]);
        off += 4;
    }
    // indices
    for (mesh.indices) |idx| {
        std.mem.writeInt(u32, buf[off..][0..4], idx, .little);
        off += 4;
    }
    return buf;
}

fn writeF32(dest: []u8, v: f32) void {
    const bits: u32 = @bitCast(v);
    std.mem.writeInt(u32, dest[0..4], bits, .little);
}

fn buildJson(allocator: std.mem.Allocator, mesh: *const Mesh, opts: ExportOptions, embedded: bool, bin_len: usize) ![]u8 {
    _ = embedded;
    return buildJsonWithUri(allocator, mesh, opts, null, bin_len);
}

fn buildJsonWithUri(
    allocator: std.mem.Allocator,
    mesh: *const Mesh,
    opts: ExportOptions,
    bin_uri: ?[]const u8,
    bin_len: usize,
) ![]u8 {
    const n = mesh.vertices.len;
    const pos_size = n * 12;
    const nrm_size = n * 12;
    const uv_size = n * 8;
    const col_size = n * 16;
    const idx_size = mesh.indices.len * 4;

    const pos_off: usize = 0;
    const nrm_off = pos_off + pos_size;
    const uv_off = nrm_off + nrm_size;
    const col_off = uv_off + uv_size;
    const idx_off = col_off + col_size;

    // Bounds for POSITION accessor
    var min_x: f32 = std.math.floatMax(f32);
    var min_y: f32 = std.math.floatMax(f32);
    var min_z: f32 = std.math.floatMax(f32);
    var max_x: f32 = -std.math.floatMax(f32);
    var max_y: f32 = -std.math.floatMax(f32);
    var max_z: f32 = -std.math.floatMax(f32);
    for (mesh.vertices) |v| {
        min_x = @min(min_x, v.position[0]);
        min_y = @min(min_y, v.position[1]);
        min_z = @min(min_z, v.position[2]);
        max_x = @max(max_x, v.position[0]);
        max_y = @max(max_y, v.position[1]);
        max_z = @max(max_z, v.position[2]);
    }

    // Zig 0.16: `ArrayList.writer()` desaparecio. El sustituto es
    // `std.Io.Writer.Allocating`, que gestiona su propio buffer.
    var aw: std.Io.Writer.Allocating = .init(allocator);
    defer aw.deinit();
    const w = &aw.writer;

    try w.writeAll("{\n");
    try w.writeAll("  \"asset\": { \"version\": \"2.0\", \"generator\": \"zigine-gen\" },\n");

    // scenes / nodes
    try w.writeAll("  \"scene\": 0,\n");
    try w.writeAll("  \"scenes\": [{ \"nodes\": [0] }],\n");
    try w.print("  \"nodes\": [{{ \"mesh\": 0, \"name\": \"{s}\" }}],\n", .{opts.mesh_name});

    // meshes
    try w.writeAll("  \"meshes\": [{\n");
    try w.print("    \"name\": \"{s}\",\n", .{opts.mesh_name});
    try w.writeAll("    \"primitives\": [{\n");
    try w.writeAll("      \"attributes\": {\n");
    try w.writeAll("        \"POSITION\": 0,\n");
    try w.writeAll("        \"NORMAL\": 1,\n");
    try w.writeAll("        \"TEXCOORD_0\": 2,\n");
    try w.writeAll("        \"COLOR_0\": 3\n");
    try w.writeAll("      },\n");
    try w.writeAll("      \"indices\": 4,\n");
    try w.writeAll("      \"material\": 0\n");
    try w.writeAll("    }]\n");
    try w.writeAll("  }],\n");

    // accessors
    try w.writeAll("  \"accessors\": [\n");
    // 0 POSITION
    try w.print("    {{ \"bufferView\": 0, \"componentType\": 5126, \"count\": {d}, \"type\": \"VEC3\", \"min\": [{d:.6}, {d:.6}, {d:.6}], \"max\": [{d:.6}, {d:.6}, {d:.6}] }},\n", .{ n, min_x, min_y, min_z, max_x, max_y, max_z });
    // 1 NORMAL
    try w.print("    {{ \"bufferView\": 1, \"componentType\": 5126, \"count\": {d}, \"type\": \"VEC3\" }},\n", .{n});
    // 2 TEXCOORD
    try w.print("    {{ \"bufferView\": 2, \"componentType\": 5126, \"count\": {d}, \"type\": \"VEC2\" }},\n", .{n});
    // 3 COLOR
    try w.print("    {{ \"bufferView\": 3, \"componentType\": 5126, \"count\": {d}, \"type\": \"VEC4\" }},\n", .{n});
    // 4 INDICES
    try w.print("    {{ \"bufferView\": 4, \"componentType\": 5125, \"count\": {d}, \"type\": \"SCALAR\" }}\n", .{mesh.indices.len});
    try w.writeAll("  ],\n");

    // bufferViews
    try w.writeAll("  \"bufferViews\": [\n");
    try w.print("    {{ \"buffer\": 0, \"byteOffset\": {d}, \"byteLength\": {d}, \"target\": 34962 }},\n", .{ pos_off, pos_size });
    try w.print("    {{ \"buffer\": 0, \"byteOffset\": {d}, \"byteLength\": {d}, \"target\": 34962 }},\n", .{ nrm_off, nrm_size });
    try w.print("    {{ \"buffer\": 0, \"byteOffset\": {d}, \"byteLength\": {d}, \"target\": 34962 }},\n", .{ uv_off, uv_size });
    try w.print("    {{ \"buffer\": 0, \"byteOffset\": {d}, \"byteLength\": {d}, \"target\": 34962 }},\n", .{ col_off, col_size });
    try w.print("    {{ \"buffer\": 0, \"byteOffset\": {d}, \"byteLength\": {d}, \"target\": 34963 }}\n", .{ idx_off, idx_size });
    try w.writeAll("  ],\n");

    // buffers
    if (bin_uri) |uri| {
        try w.print("  \"buffers\": [{{ \"byteLength\": {d}, \"uri\": \"{s}\" }}],\n", .{ bin_len, uri });
    } else {
        try w.print("  \"buffers\": [{{ \"byteLength\": {d} }}],\n", .{bin_len});
    }

    // materials + optional textures
    const has_albedo = opts.albedo_uri != null;
    const has_normal = opts.normal_uri != null;

    try w.writeAll("  \"materials\": [{\n");
    try w.writeAll("    \"name\": \"material\",\n");
    try w.writeAll("    \"pbrMetallicRoughness\": {\n");
    try w.print("      \"baseColorFactor\": [{d:.4}, {d:.4}, {d:.4}, {d:.4}],\n", .{ opts.base_color[0], opts.base_color[1], opts.base_color[2], opts.base_color[3] });
    try w.print("      \"metallicFactor\": {d:.4},\n", .{opts.metallic});
    try w.print("      \"roughnessFactor\": {d:.4}", .{opts.roughness});
    if (has_albedo) {
        try w.writeAll(",\n      \"baseColorTexture\": { \"index\": 0 }\n");
    } else {
        try w.writeAll("\n");
    }
    try w.writeAll("    }");
    if (has_normal) {
        try w.writeAll(",\n    \"normalTexture\": { \"index\": 1 }\n");
    } else {
        try w.writeAll("\n");
    }
    try w.writeAll("  }]");

    if (has_albedo or has_normal) {
        try w.writeAll(",\n  \"textures\": [");
        var tex_i: u32 = 0;
        if (has_albedo) {
            try w.print("{{ \"source\": {d} }}", .{tex_i});
            tex_i += 1;
        }
        if (has_normal) {
            if (has_albedo) try w.writeAll(", ");
            try w.print("{{ \"source\": {d} }}", .{tex_i});
        }
        try w.writeAll("],\n  \"images\": [");
        var first = true;
        if (opts.albedo_uri) |uri| {
            try w.print("{{ \"uri\": \"{s}\" }}", .{uri});
            first = false;
        }
        if (opts.normal_uri) |uri| {
            if (!first) try w.writeAll(", ");
            try w.print("{{ \"uri\": \"{s}\" }}", .{uri});
        }
        try w.writeAll("]");
    }

    try w.writeAll("\n}\n");
    return try aw.toOwnedSlice();
}

test "gltf: build bin size" {
    const mesh = try mesh_mod.Mesh.cube(std.testing.allocator);
    defer {
        var m = mesh;
        m.deinit();
    }
    const bin = try buildBinBuffer(std.testing.allocator, &mesh);
    defer std.testing.allocator.free(bin);
    // 8 verts * (12+12+8+16) + 36*4 = 8*48 + 144 = 384+144 = 528
    try std.testing.expectEqual(@as(usize, 528), bin.len);
}
