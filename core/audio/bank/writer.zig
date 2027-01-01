//! Escritor del banco: los registros del schema van al wire tal cual, por Kati.
//!
//! Sin codificacion por registro: una pasada de CRC32C y un memcpy por seccion.
//! BIG O: O(bytes). Memoria: la del caller; cero asignaciones.

const std = @import("std");
const kati = @import("kati");
const schema = @import("schema.zig");

pub const Tables = struct {
    meta: schema.Meta,
    graph: []const schema.GraphNode = &.{},
    events: []const schema.Event = &.{},
    automation: []const schema.Breakpoint = &.{},
    decision: []const schema.DecisionRow = &.{},
    sample_refs: []const schema.SampleRef = &.{},
};

/// Escribe las seis secciones de v0 (vacias incluidas). Devuelve los bytes usados.
pub fn write(out: []u8, t: Tables) kati.section.Error!usize {
    var doc = kati.section.Doc.init();
    const meta = [_]schema.Meta{t.meta};
    try add(&doc, .meta, schema.Meta, &meta);
    try add(&doc, .graph, schema.GraphNode, t.graph);
    try add(&doc, .events, schema.Event, t.events);
    try add(&doc, .automation, schema.Breakpoint, t.automation);
    try add(&doc, .decision, schema.DecisionRow, t.decision);
    try add(&doc, .sample_refs, schema.SampleRef, t.sample_refs);
    return doc.write(out, 0, 0);
}

fn add(doc: *kati.section.Doc, kind: schema.Kind, comptime T: type, records: []const T) kati.section.Error!void {
    const data = std.mem.sliceAsBytes(records);
    try doc.add(@backingInt(kind), @sizeOf(T), records.len, @alignOf(T), data, data.len);
}
