//! Schema v0 del banco de audio: CONTRATO CONGELADO (M0).
//!
//! Solo dominio: ids de seccion y registros de ancho fijo. El contenedor (cabecera,
//! directorio, CRC32C) es de Kati (`third_party/kati/zig/src/section.zig`). Los ids,
//! anchos e invariantes no cambian sin una decision de version (rebake).
//! El registro en memoria es el registro en el wire (little endian, sin conversion).

const std = @import("std");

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

comptime {
    std.debug.assert(@import("builtin").cpu.arch.endian() == .little);
    for (.{ Meta, GraphNode, Event, Breakpoint, DecisionRow, SampleRef }) |T| {
        std.debug.assert(@sizeOf(T) == T.size_bytes);
    }
}
