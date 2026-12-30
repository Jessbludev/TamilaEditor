//! Tests del TextureGenerator (Test-First).
//! Ejecutar: zig test src/gen/texture/generator_test.zig

const std = @import("std");
const testing = std.testing;
const generator = @import("generator.zig");
const nodes = @import("nodes.zig");

test "noise fbm produces values in approx [-1, 1]" {
    const params = nodes.NoiseParams{
        .seed = 42,
        .frequency = 0.05,
        .octaves = 4,
    };
    var min_v: f32 = 999.0;
    var max_v: f32 = -999.0;
    var y: f32 = 0;
    while (y < 32) : (y += 1) {
        var x: f32 = 0;
        while (x < 32) : (x += 1) {
            const v = nodes.fbm2(x, y, params);
            min_v = @min(min_v, v);
            max_v = @max(max_v, v);
        }
    }
    try testing.expect(min_v >= -1.1);
    try testing.expect(max_v <= 1.1);
    try testing.expect(max_v > min_v); // no es constante
}

test "noise is deterministic for same seed" {
    const params = nodes.NoiseParams{ .seed = 12345, .frequency = 0.1, .octaves = 3 };
    const a = nodes.fbm2(10.5, 20.3, params);
    const b = nodes.fbm2(10.5, 20.3, params);
    try testing.expectEqual(a, b);
}

test "different seeds produce different values" {
    const p1 = nodes.NoiseParams{ .seed = 1, .frequency = 0.1, .octaves = 3 };
    const p2 = nodes.NoiseParams{ .seed = 2, .frequency = 0.1, .octaves = 3 };
    const a = nodes.fbm2(5.0, 5.0, p1);
    const b = nodes.fbm2(5.0, 5.0, p2);
    try testing.expect(a != b);
}

test "generate produces correct buffer sizes" {
    const allocator = testing.allocator;
    const cfg = generator.TextureConfig{
        .width = 64,
        .height = 64,
        .seed = 99,
    };
    var result = try generator.generate(allocator, cfg);
    defer result.deinit();

    try testing.expectEqual(@as(usize, 64 * 64 * 4), result.albedo.len);
    try testing.expectEqual(@as(usize, 64 * 64 * 4), result.normal.len);
    try testing.expectEqual(@as(u32, 64), result.width);
    try testing.expectEqual(@as(u32, 64), result.height);
}

test "albedo alpha channel is 255" {
    const allocator = testing.allocator;
    var result = try generator.generate(allocator, .{ .width = 16, .height = 16, .seed = 7 });
    defer result.deinit();

    var i: usize = 3;
    while (i < result.albedo.len) : (i += 4) {
        try testing.expectEqual(@as(u8, 255), result.albedo[i]);
    }
}

test "normal map Z component is mostly high (up-facing)" {
    const allocator = testing.allocator;
    var result = try generator.generate(allocator, .{
        .width = 32,
        .height = 32,
        .seed = 1,
        .normal_strength = 0.5, // suave
    });
    defer result.deinit();

    // En un normal map, el canal Z (azul) debe estar cerca de 255 cuando el terreno es suave
    var sum_z: u32 = 0;
    var count: u32 = 0;
    var i: usize = 2;
    while (i < result.normal.len) : (i += 4) {
        sum_z += result.normal[i];
        count += 1;
    }
    const avg_z = sum_z / count;
    try testing.expect(avg_z > 180); // mayoritariamente hacia arriba
}

test "writePng creates a non-empty file" {
    const allocator = testing.allocator;
    var result = try generator.generate(allocator, .{ .width = 32, .height = 32, .seed = 5 });
    defer result.deinit();

    const tmp_dir = "tmp_test_tex";
    try std.Io.Dir.cwd().createDirPath(testing.io, tmp_dir);
    defer std.Io.Dir.cwd().deleteTree(testing.io, tmp_dir) catch {};

    const path = tmp_dir ++ "/test_albedo.png";
    try generator.writePng(testing.io, path, result.albedo, result.width, result.height);

    const file = try std.Io.Dir.cwd().openFile(testing.io, path, .{});
    defer file.close(testing.io);
    const stat = try file.stat(testing.io);
    try testing.expect(stat.size > 50); // al menos signature + IHDR
}
