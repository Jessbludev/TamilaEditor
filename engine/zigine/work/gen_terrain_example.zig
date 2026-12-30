//! Ejemplo: generar texturas + terreno y exportar GLB.
//! Compilar/ejecutar vía:
//!   zig build gen -- texture --size 256 --seed 42 --out ./out/demo
//!   zig build gen -- terrain --res 64 --seed 42 --out ./out/demo/terrain.glb
//!
//! O como librería:
//!   const zigine = @import("zigine");
//!   var mesh = try zigine.gen.generateTerrainMesh(allocator, .{ .resolution = 64, .seed = 42 });
//!   try zigine.gen.writeGlb("terrain.glb", &mesh, .{ .mesh_name = "terrain" });

const std = @import("std");
const generator = @import("../src/gen/texture/generator.zig");
const heightmap = @import("../src/gen/mesh/heightmap.zig");
const gltf = @import("../src/gen/export/gltf.zig");

pub fn main() !void {
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    defer _ = gpa.deinit();
    const allocator = gpa.allocator();

    const out = "./examples/gen_demo";
    try std.fs.cwd().makePath(out);

    // 1. Texturas
    try generator.generateAndWrite(allocator, .{
        .width = 256,
        .height = 256,
        .seed = 42,
    }, out);
    std.debug.print("texturas → {s}/albedo.png + normal.png\n", .{out});

    // 2. Terreno
    var mesh = try heightmap.generateTerrainMesh(allocator, .{
        .resolution = 64,
        .size = 32,
        .height_scale = 8,
        .seed = 42,
    });
    defer mesh.deinit();
    std.debug.print("mesh {d} verts {d} indices\n", .{ mesh.vertices.len, mesh.indices.len });

    // 3. Export GLB + OBJ
    const glb_path = out ++ "/terrain.glb";
    const obj_path = out ++ "/terrain.obj";
    try gltf.writeGlb(glb_path, &mesh, .{
        .mesh_name = "terrain",
        .albedo_uri = "albedo.png",
        .normal_uri = "normal.png",
    });
    try heightmap.writeObj(obj_path, &mesh);
    std.debug.print("export → {s} + {s}\n", .{ glb_path, obj_path });
}
