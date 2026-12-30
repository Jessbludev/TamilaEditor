// core/event/goose_abi.zig — lado Zig de la frontera con los módulos Goose.
//
// Espejo de `core/event/goose_abi.h`. Aquí vive la regla que la frontera no puede
// violar: **un payload con un puntero dentro no compila**.
//
// La comprobación es de compilación (comptime), no un test que se pueda saltar: el
// campo que se añada con un tipo no plano rompe el build.
//
// BIG O por operación:
//   eventPoll   : O(1) — lee el siguiente evento del bus.
//   eventEmit   : O(1) — encola un evento hacia el engine.
//   readState   : O(1) — copia del estado plano del módulo.

const std = @import("std");

/// Referencia a una entidad: índice + generación. Nunca un puntero.
pub const Handle = extern struct {
    index: u32,
    generation: u32,
};

/// Evento plano que cruza la frontera.
pub const Event = extern struct {
    kind: u32,
    module: u32,
    target: Handle,
    a: u64,
    b: u64,
    seq: u64,
};

/// Estado plano que un módulo expone a su ventana.
pub const State = extern struct {
    kind: u32,
    count: u32,
    a: u64,
    b: u64,
    f: f32,
};

/// Tipos de evento que el engine entrega a un módulo.
pub const EventKind = struct {
    pub const none: u32 = 0;
    pub const scene_object_created: u32 = 1;
    pub const scene_object_destroyed: u32 = 2;
    pub const transform_changed: u32 = 3;
    pub const timeline_playhead: u32 = 4;
    pub const timeline_clip: u32 = 5;
    pub const asset_imported: u32 = 6;
    pub const diagnostic: u32 = 7;
    pub const module_command: u32 = 8;
    pub const module_event: u32 = 9;
};

/// Comprueba en tiempo de compilación que un tipo es plano: sin punteros, sin
/// slices, sin opcionales y sin funciones. Los enteros y los flotantes pasan.
/// O(1) por campo: se evalúa en compilación, no se ejecuta en runtime.
pub fn isFlat(comptime T: type) bool {
    return comptime outer: {
        const info = @typeInfo(T);
        break :outer switch (info) {
            .int, .float, .bool, .void, .@"enum" => true,
            .@"struct" => |s| struct_blk: {
                for (s.field_types) |ft| {
                    if (!isFlat(ft)) break :struct_blk false;
                }
                break :struct_blk true;
            },
            .@"union" => |u| union_blk: {
                for (u.field_types) |ft| {
                    if (!isFlat(ft)) break :union_blk false;
                }
                break :union_blk true;
            },
            else => false,
        };
    };
}

comptime {
    // Si alguien mete un puntero en cualquiera de estos payloads, el build falla.
    if (!isFlat(Event)) @compileError("el evento hacia Goose debe ser plano: sin punteros");
    if (!isFlat(State)) @compileError("el estado hacia Goose debe ser plano: sin punteros");
    if (!isFlat(Handle)) @compileError("el handle debe ser plano: indice + generacion");
    if (@sizeOf(Event) != 40) @compileError("el evento debe medir 40 bytes (ver goose_abi.h)");
    if (@sizeOf(State) != 32) @compileError("el estado debe medir 32 bytes (ver goose_abi.h)");
}

const testing = std.testing;

test "los payloads de la frontera Goose son planos" {
    try testing.expect(isFlat(Event));
    try testing.expect(isFlat(State));
    try testing.expect(isFlat(Handle));
}

test "un tipo con puntero NO es plano (el guardián funciona)" {
    const ConPuntero = struct { p: *u8 };
    const ConSlice = struct { s: []const u8 };
    const ConOpcional = struct { o: ?*u8 };
    try testing.expect(!isFlat(ConPuntero));
    try testing.expect(!isFlat(ConSlice));
    try testing.expect(!isFlat(ConOpcional));
}

test "los tamaños del evento coinciden con los del header C" {
    try testing.expectEqual(@as(usize, 40), @sizeOf(Event));
    try testing.expectEqual(@as(usize, 32), @sizeOf(State));
    try testing.expectEqual(@as(usize, 8), @sizeOf(Handle));
}