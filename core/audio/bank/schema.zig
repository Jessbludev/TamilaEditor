//! Schema v0 del banco de audio — CONTRATO CONGELADO (M0).
//!
//! Este fichero es el contrato, no una implementación: los ids de seccion, los anchos de
//! registro y las invariantes **no cambian** sin una decision de version (rebake).
//!
//! BIG O por carga (una vez, hilo de control):
//!   Lectura del directorio : O(S) con S = secciones (6 en v0).
//!   CRC por seccion        : O(bytes) — una pasada por el payload.
//!   Invariantes de dominio : O(E + A + G) con E = eventos, A = automaticos, G = nodos.
//! Memoria: cero asignaciones; los spans apuntan al buffer del caller.
//!
//! Layout del contenedor (v2 del formato, ver skill tamila-pbr-wire):
//!
//!   HEADER   "PBR\x01" (4) | FLAGS u8 (bit 5 = has-sections) | SCHEMA_HASH u64 LE
//!            | PAYLOAD_LEN varint (LEB128) | relleno cero hasta 64 bytes
//!   PAYLOAD  SECTION_COUNT u32 LE | directorio (40 B por seccion) | payloads alineados
//!
//! SCHEMA_HASH vale 0 en el banco de audio v0: el hash del formato es provisional y la
//! version del schema de audio vive en META.schema_version. M0 congela esa decision.

const std = @import("std");

pub const magic = "PBR\x01";
pub const flag_compressed: u8 = 1 << 0;
pub const flag_encrypted: u8 = 1 << 1;
pub const flag_has_schema: u8 = 1 << 2;
pub const flag_has_mux: u8 = 1 << 3;
pub const flag_big_endian: u8 = 1 << 4;
pub const flag_has_sections: u8 = 1 << 5;

/// Alineacion del payload: el contenedor exige 64 bytes.
pub const payload_align: usize = 64;
/// Tamano de una entrada del directorio.
pub const dir_entry_size: usize = 40;
/// Secciones maxima (v0 usa 6).
pub const max_sections: usize = 16;

/// Version del schema de audio (M0). Sube solo con una decision de version.
pub const schema_version: u32 = 0;

/// Ids de seccion: propiedad del schema de audio, opacos para el formato.
pub const Kind = enum(u32) {
    meta = 1,
    graph = 2,
    events = 3,
    automation = 4,
    decision = 5,
    sample_refs = 6,
};

/// Metadatos del banco. 40 B.
pub const Meta = extern struct {
    schema_version: u32,
    sample_rate: u32,
    seed: u64,
    loop_start: i64,
    loop_end: i64,
    node_count: u32,
    flags: u32,

    pub const size_bytes = 40;
};

/// Nodo del grafo. 32 B.
pub const GraphNode = extern struct {
    id: u32,
    kind: u32,
    input: u32,
    _pad: u32,
    freq: f32,
    cutoff: f32,
    q: f32,
    gain: f32,

    pub const size_bytes = 32;
    pub const none: u32 = 0xffff_ffff;
};

/// Evento de control. 24 B.
pub const Event = extern struct {
    frame: i64,
    node: u32,
    param: u32,
    value: f32,
    kind: u32,

    pub const size_bytes = 24;
};

/// Punto de ruptura de automatizacion. 16 B.
pub const Breakpoint = extern struct {
    frame: i64,
    value: f32,
    interp: u32,

    pub const size_bytes = 16;
};

/// Fila de tabla de decision. 12 B.
pub const DecisionRow = extern struct {
    next: u32,
    weight_cum: u32,
    payload: u32,

    pub const size_bytes = 12;
};

/// Referencia a una muestra del CAS. 24 B.
pub const SampleRef = extern struct {
    sample_id: u32,
    flags: u32,
    offset: u64,
    length: u32,
    _pad: u32,

    pub const size_bytes = 24;
};

/// Entrada del directorio de secciones. 40 B, little endian.
pub const DirEntry = extern struct {
    kind: u32,
    record_size: u32,
    offset: u64,
    size: u64,
    count: u64,
    /// El byte 32 del registro. En Zig 'align' es palabra reservada: el nombre del
    /// campo en C es 'align' y el layout es identico.
    align_bytes: u32,
    crc32c: u32,

    pub const size_bytes = 40;
};

/// CRC32C (Castagnoli). Tabla en comptime, 0 bytes en runtime. O(n).
pub fn crc32c(data: []const u8) u32 {
    const poly: u32 = 0x82F63B78;
    const table = comptime blk: {
        @setEvalBranchQuota(4000);
        var t: [256]u32 = undefined;
        for (0..256) |i| {
            var c: u32 = @intCast(i);
            for (0..8) |_| {
                c = if (c & 1 != 0) (c >> 1) ^ poly else c >> 1;
            }
            t[i] = c;
        }
        break :blk t;
    };
    var crc: u32 = 0xffffffff;
    for (data) |b| {
        crc = table[@as(u8, @truncate(crc ^ b))] ^ (crc >> 8);
    }
    return crc ^ 0xffffffff;
}

/// Tamano en bytes de un LEB128 sin signo.
pub fn lebSize(value: u64) usize {
    var n: usize = 1;
    var v = value;
    while (v >= 0x80) : (v >>= 7) n += 1;
    return n;
}

/// Escribe un LEB128 sin signo. Devuelve los bytes escritos.
pub fn writeLeb(out: []u8, value: u64) usize {
    var v = value;
    var n: usize = 0;
    while (true) {
        var byte: u8 = @truncate(v & 0x7f);
        v >>= 7;
        if (v != 0) byte |= 0x80;
        out[n] = byte;
        n += 1;
        if (v == 0) break;
    }
    return n;
}

/// Lee un LEB128 sin signo. Devuelve el valor y los bytes leidos.
pub fn readLeb(data: []const u8) !struct { value: u64, len: usize } {
    var value: u64 = 0;
    var shift: u6 = 0;
    var i: usize = 0;
    while (i < data.len) {
        const byte = data[i];
        value |= @as(u64, byte & 0x7f) << shift;
        i += 1;
        if (byte & 0x80 == 0) return .{ .value = value, .len = i };
        shift += 7;
        if (shift >= 64) return error.InvalidVarint;
    }
    return error.Truncated;
}

test "el CRC32C coincide con el vector conocido" {
    try std.testing.expectEqual(@as(u32, 0xe3069283), crc32c("123456789"));
    try std.testing.expectEqual(@as(u32, 0), crc32c(""));
}

test "el LEB128 codifica como el formato" {
    const cases = [_]u64{ 0, 1, 127, 128, 16384, 0xffffffffffffffff };
    for (cases) |v| {
        var buf: [10]u8 = undefined;
        const n = writeLeb(&buf, v);
        try std.testing.expectEqual(lebSize(v), n);
        const back = try readLeb(buf[0..n]);
        try std.testing.expectEqual(v, back.value);
        try std.testing.expectEqual(n, back.len);
    }
}
