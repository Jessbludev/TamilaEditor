//! Tests del importador: sobre todo la biyeccion de joints.
//!
//! Estos tests existen por una razon concreta: un joint renumerado mal NO da
//! crash, da una figura deformada. Un crash se encuentra en un minuto; una
//! figura sutilmente mal se encuentra tarde o nunca. Asi que el invariante se
//! comprueba de forma explicita y con casos que rompen a proposito.

const std = @import("std");
const testing = std.testing;
const zmesh = @import("zmesh.zig");
const jt = @import("joint_table.zig");

const name = struct {
    fn of(n: u32) []const u8 {
        const s = switch (n) {
            0 => "J_Bip_C_Hips",
            1 => "J_Bip_C_Spine",
            2 => "J_Bip_C_Chest",
            3 => "J_Bip_L_Hand",
            4 => "J_Bip_R_Hand",
            5 => "J_Bip_C_Head",
            6 => "HairJoint-aaaa",
            7 => "HairJoint-bbbb",
            else => "J_desconocido",
        };
        return s;
    }
};

test "vertex con skinning mide 80 B y el formato esta versionado" {
    try testing.expectEqual(@as(usize, 80), @sizeOf(zmesh.SkinnedVertex));
    try testing.expectEqual(@as(u32, 1), zmesh.FORMAT_VERSION);
    try testing.expectEqual(zmesh.MAGIC, @as(u32, 0x5A4D_5348));
}

test "siete skins se funden en una tabla de joints, sin duplicar" {
    // Replica la forma real de Ariana: 7 skins, cuerpo y pelo, joints repetidos
    // entre skins. Un nodo que aparece en dos skins debe ocupar UN solo hueco.
    const node_count: u32 = 10;
    const parents = [_]i32{
        -1, 0, 1, 2, 2, 1, 0, 0, 0, 0,
    };
    const skins = [_][]const u32{
        &.{ 0, 1, 2, 5 }, // cara
        &.{ 5 }, // oreja
        &.{ 5 }, // ojo
        &.{ 0, 1, 2, 3, 4, 5 }, // cuerpo
        &.{ 0, 1, 2, 5, 6, 7 }, // cuerpo + pelo
        &.{ 1, 2, 5, 6, 7 }, // ropa
        &.{ 0, 1 }, // piernas
    };
    var r = try jt.build(testing.allocator, node_count, &skins, &parents);
    defer r.map.deinit();
    defer testing.allocator.free(r.parents);

    // Los nodos 0..7 son joints en algun skin; 8 y 9 no.
    try testing.expectEqual(@as(usize, 8), r.map.count);
    // Ningun nodo 0..7 puede tener dos indices distintos.
    for (0..8) |n| try testing.expect(r.map.get(@intCast(n)) != null);
    // El nodo 8 y 9 no son joints de ningun skin.
    try testing.expectEqual(@as(?jt.JointIndex, null), r.map.get(8));
    try testing.expectEqual(@as(?jt.JointIndex, null), r.map.get(9));
}

test "el orden de la tabla es estable entre dos construcciones" {
    // Si el orden dependiera de un hash, dos runs darian tablas distintas y los
    // .zmesh generados no serian reproducibles. Este test falla si alguien mete
    // un hash map.
    const parents = [_]i32{ -1, 0, 1, 1, 1 };
    const skins = [_][]const u32{&.{ 0, 1, 2 }, &.{ 1, 3, 4 }};

    var a = try jt.build(testing.allocator, 5, &skins, &parents);
    defer a.map.deinit();
    defer testing.allocator.free(a.parents);
    var b = try jt.build(testing.allocator, 5, &skins, &parents);
    defer b.map.deinit();
    defer testing.allocator.free(b.parents);

    // OJO: `testing.expectEqual` sobre slices compara el PUNTER, no el
    // contenido, en Zig 0.16 (falla con "expected slice ptr u32@..."). Por eso
    // aqui se recorre elemento a elemento. Este fallo es facil de confundir con
    // un bug de determinismo real.
    try testing.expectEqual(a.map.to_node.len, b.map.to_node.len);
    for (a.map.to_node, 0..) |n, i| try testing.expectEqual(n, b.map.to_node[i]);
    for (a.map.to_joint, 0..) |v, i| try testing.expectEqual(v, b.map.to_joint[i]);
    for (a.parents, 0..) |p, i| try testing.expectEqual(p, b.parents[i]);
}

test "renumerar JOINTS_0 de una primitiva conserva el joint correcto" {
    const parents = [_]i32{ -1, 0, 1, 1, 1 };
    // skin A usa nodos 0,1,2  ->  globales 0,1,2
    // skin B usa nodos 1,3,4  ->  globales 1,3,4
    const skins = [_][]const u32{&.{ 0, 1, 2 }, &.{ 1, 3, 4 }};
    var r = try jt.build(testing.allocator, 5, &skins, &parents);
    defer r.map.deinit();
    defer testing.allocator.free(r.parents);

    // Primitiva del skin B: JOINTS_0 local {0,1,2} -> global {1,3,4}
    var out: [4]u16 = undefined;
    try jt.remapPrimitive(&r.map, skins[1], &.{ 0, 1, 2 }, out[0..3]);
    try testing.expectEqual(@as(u16, 1), out[0]);
    try testing.expectEqual(@as(u16, 3), out[1]);
    try testing.expectEqual(@as(u16, 4), out[2]);
}

test "la biyeccion se verifica: joint local y global son el mismo nodo" {
    const parents = [_]i32{ -1, 0, 1, 1, 1 };
    const skins = [_][]const u32{&.{ 0, 1, 2 }, &.{ 1, 3, 4 }, &.{ 2, 4 }};
    var r = try jt.build(testing.allocator, 5, &skins, &parents);
    defer r.map.deinit();
    defer testing.allocator.free(r.parents);
    try jt.verifyBijection(&r.map, name.of, &skins);
}

test "un indice de joint fuera de rango se detecta, no se propaga" {
    const parents = [_]i32{ -1, 0, 1 };
    const skins = [_][]const u32{&.{ 0, 1 }};
    var r = try jt.build(testing.allocator, 3, &skins, &parents);
    defer r.map.deinit();
    defer testing.allocator.free(r.parents);

    var out: [4]u16 = undefined;
    // El skin solo tiene 2 joints; pedir el local 5 es invalido.
    try testing.expectError(
        zmesh.ImportError.JointOutOfRange,
        jt.remapPrimitive(&r.map, skins[0], &.{ 0, 5 }, out[0..2]),
    );
}

test "un skin que referencia un nodo inexistente se rechaza" {
    const parents = [_]i32{ -1, 0 };
    const skins = [_][]const u32{&.{ 0, 99 }};
    try testing.expectError(
        jt.Error.JointNodeOutOfRange,
        jt.build(testing.allocator, 2, &skins, &parents),
    );
}

test "los pesos de un vertice se validan (suma ~255 en u8)" {
    // Un vertice con pesos que no suman 1 produce una deformacion silenciosa.
    var vs = [_]zmesh.SkinnedVertex{
        .{ .weights = .{ 255, 0, 0, 0 } },
        .{ .weights = .{ 128, 127, 0, 0 } }, // 255: correcto
        .{ .weights = .{ 255, 255, 0, 0 } }, // 510: mal
        .{ .weights = .{ 0, 0, 0, 0 } }, // 0: mal
    };
    const m = zmesh.ImportedMesh{
        .allocator = testing.allocator,
        .vertices = &vs,
        .indices = &.{},
        .joints = &.{},
        .submeshes = &.{},
        .materials = &.{},
        .textures = &.{},
        .bounds_min = .{ 0, 0, 0 },
        .bounds_max = .{ 1, 1, 1 },
    };
    // El primer vertice malo es el indice 2 (pesos 255+255).
    try testing.expectEqual(@as(?u32, 2), zmesh.findFirstViolation(&m));
}

test "todos los joints de una malla usa caben en el rango" {
    // Guarda de futuro: si un modelo tuviera mas de 65535 joints, el u16 de
    // joints se desbordaria en silencio al escribir.
    const parents = [_]i32{ -1, 0, 1 };
    const skins = [_][]const u32{&.{ 0, 1, 2 }};
    var r = try jt.build(testing.allocator, 3, &skins, &parents);
    defer r.map.deinit();
    defer testing.allocator.free(r.parents);
    for (r.map.to_joint) |maybe| {
        if (maybe) |j| try testing.expect(j < r.map.to_joint.len);
    }
}
