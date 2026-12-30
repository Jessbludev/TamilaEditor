//! Lector del banco (M2) — carga, valida fail-closed y expone spans zero-copy.
//!
//! Ruta: control (carga del banco). El hilo de audio **nunca** parsea: recibe spans.
//!
//! BIG O por carga:
//!   Directorio        : O(S) con S = secciones.
//!   CRC por seccion   : O(bytes) — una pasada.
//!   Invariantes       : O(E + A + G + D) con E = eventos, A = automaticos, G = nodos,
//!                       D = filas de decision.
//! Memoria: **cero asignaciones**; los spans apuntan al buffer del caller.
//!
//! El buffer del caller debe estar **alineado a 8 bytes** (o 64): el acceso a los
//! registros es tipado y sin copia. El motor usa memoria del allocator o un mmap, que
//! lo cumplen; un buffer desalineado se rechaza con UnalignedBuffer, nunca se hace un
//! cast inseguro.
//!
//! Fail-closed: un banco invalido se rechaza con un codigo especifico. Nunca se
//! "repara" en runtime: el runtime es el proceso del juego, no una herramienta de
//! recuperacion.

const std = @import("std");
const schema = @import("schema.zig");

pub const Error = error{
    InvalidMagic,
    InvalidFlags,
    Truncated,
    InvalidPayloadLen,
    SectionTooMany,
    SectionOutOfRange,
    SectionOverlap,
    SectionCountMismatch,
    SectionAlignment,
    SectionCrcMismatch,
    SectionMissing,
    SectionDuplicated,
    BadRecordSize,
    EventsNotMonotonic,
    AutomationNotMonotonic,
    UnknownNode,
    NodeIdNotDense,
    GraphCycle,
    WeightsNotMonotonic,
    InvalidVarint,
    UnalignedBuffer,
};

pub const Bank = struct {
    /// El buffer del caller (el banco entero, tal cual se leyo).
    bytes: []const u8,
    meta: schema.Meta,
    graph: []const schema.GraphNode,
    events: []const schema.Event,
    automation: []const schema.Breakpoint,
    decision: []const schema.DecisionRow,
    sample_refs: []const schema.SampleRef,

    /// Carga y valida. Cero asignaciones: todo son spans sobre bytes.
    pub fn load(bytes: []const u8) Error!Bank {
        if (bytes.len < 14) return Error.Truncated;
        if (!std.mem.eql(u8, bytes[0..4], schema.magic)) return Error.InvalidMagic;
        const flags = bytes[4];
        if (flags & schema.flag_has_sections == 0) return Error.InvalidFlags;
        if (flags & 0xc0 != 0) return Error.InvalidFlags; // bits reservados a 1

        const leb = schema.readLeb(bytes[13..]) catch return Error.Truncated;
        const payload_len = leb.value;
        const header_len = alignUp(13 + leb.len, schema.payload_align);
        if (header_len > bytes.len) return Error.Truncated;
        if (payload_len > bytes.len - header_len) return Error.InvalidPayloadLen;

        const payload = bytes[header_len .. header_len + payload_len];
        if (payload.len < 4) return Error.Truncated;
        const n_sections = std.mem.readInt(u32, payload[0..4], .little);
        if (n_sections > schema.max_sections) return Error.SectionTooMany;
        const dir_size = @as(usize, n_sections) * schema.dir_entry_size;
        if (payload.len < 4 + dir_size) return Error.Truncated;

        var entries: [schema.max_sections]schema.DirEntry = undefined;
        for (0..n_sections) |i| {
            const off = 4 + i * schema.dir_entry_size;
            const e = payload[off .. off + schema.dir_entry_size];
            entries[i] = .{
                .kind = std.mem.readInt(u32, e[0..4], .little),
                .record_size = std.mem.readInt(u32, e[4..8], .little),
                .offset = std.mem.readInt(u64, e[8..16], .little),
                .size = std.mem.readInt(u64, e[16..24], .little),
                .count = std.mem.readInt(u64, e[24..32], .little),
                .align_bytes = std.mem.readInt(u32, e[32..36], .little),
                .crc32c = std.mem.readInt(u32, e[36..40], .little),
            };
        }

        // --- invariante 1: estructura (offset, solape, conteo, alineacion, CRC) ---
        for (entries[0..n_sections], 0..) |e, i| {
            const end = e.offset + e.size;
            if (e.offset < header_len or end > bytes.len) return Error.SectionOutOfRange;
            if (e.align_bytes == 0 or (e.align_bytes & (e.align_bytes - 1)) != 0) return Error.SectionAlignment;
            if (e.offset % e.align_bytes != 0) return Error.SectionAlignment;
            if (e.record_size > 0) {
                if (e.count * e.record_size != e.size) return Error.SectionCountMismatch;
            } else if (e.count != 1) {
                return Error.SectionCountMismatch;
            }
            if (schema.crc32c(bytes[e.offset..end]) != e.crc32c) return Error.SectionCrcMismatch;
            // solape: los payloads no pueden pisarse
            for (entries[0..i]) |o| {
                const o_end = o.offset + o.size;
                if (e.offset < o_end and o.offset < end) return Error.SectionOverlap;
            }
        }

        var bank = Bank{
            .bytes = bytes,
            .meta = undefined,
            .graph = &.{},
            .events = &.{},
            .automation = &.{},
            .decision = &.{},
            .sample_refs = &.{},
        };

        var seen_meta = false;
        var seen_graph = false;
        var seen_events = false;
        var seen_auto = false;
        var seen_decision = false;
        var seen_refs = false;

        for (entries[0..n_sections]) |e| {
            const data = bytes[e.offset .. e.offset + e.size];
            switch (e.kind) {
                @intFromEnum(schema.Kind.meta) => {
                    if (seen_meta) return Error.SectionDuplicated;
                    seen_meta = true;
                    if (e.record_size != schema.Meta.size_bytes) return Error.BadRecordSize;
                    if (data.len < schema.Meta.size_bytes) return Error.SectionCountMismatch;
                    bank.meta = readMeta(data);
                },
                @intFromEnum(schema.Kind.graph) => {
                    if (seen_graph) return Error.SectionDuplicated;
                    seen_graph = true;
                    bank.graph = try asRecords(schema.GraphNode, data, e.count, e.record_size, e.align_bytes);
                },
                @intFromEnum(schema.Kind.events) => {
                    if (seen_events) return Error.SectionDuplicated;
                    seen_events = true;
                    bank.events = try asRecords(schema.Event, data, e.count, e.record_size, e.align_bytes);
                },
                @intFromEnum(schema.Kind.automation) => {
                    if (seen_auto) return Error.SectionDuplicated;
                    seen_auto = true;
                    bank.automation = try asRecords(schema.Breakpoint, data, e.count, e.record_size, e.align_bytes);
                },
                @intFromEnum(schema.Kind.decision) => {
                    if (seen_decision) return Error.SectionDuplicated;
                    seen_decision = true;
                    bank.decision = try asRecords(schema.DecisionRow, data, e.count, e.record_size, e.align_bytes);
                },
                @intFromEnum(schema.Kind.sample_refs) => {
                    if (seen_refs) return Error.SectionDuplicated;
                    seen_refs = true;
                    bank.sample_refs = try asRecords(schema.SampleRef, data, e.count, e.record_size, e.align_bytes);
                },
                else => {
                    // seccion desconocida: se salta (compatibilidad hacia adelante)
                },
            }
        }

        if (!seen_meta) return Error.SectionMissing;
        if (!seen_graph) return Error.SectionMissing;
        if (bank.meta.schema_version != schema.schema_version) return Error.SectionMissing;

        // --- invariante 2: monotonía de los frames ---
        var prev: i64 = std.math.minInt(i64);
        for (bank.events) |ev| {
            if (ev.frame < prev) return Error.EventsNotMonotonic;
            prev = ev.frame;
        }
        prev = std.math.minInt(i64);
        for (bank.automation) |bp| {
            if (bp.frame < prev) return Error.AutomationNotMonotonic;
            prev = bp.frame;
        }

        // --- invariante 3: las referencias resuelven ---
        for (bank.graph, 0..) |node, i| {
            if (node.id != i) return Error.NodeIdNotDense;
            if (node.input != schema.GraphNode.none and node.input >= bank.graph.len) return Error.UnknownNode;
        }
        for (bank.events) |ev| {
            if (ev.node >= bank.graph.len) return Error.UnknownNode;
        }

        // --- invariante 4: el grafo es acíclico ---
        for (bank.graph) |_| {
            var steps: usize = 0;
            var cur: u32 = 0;
            while (steps <= bank.graph.len) : (steps += 1) {
                const node = bank.graph[cur];
                if (node.input == schema.GraphNode.none) break;
                cur = node.input;
                if (steps == bank.graph.len) return Error.GraphCycle;
            }
        }

        // --- invariante 5: la aritmética entera de la decisión ---
        var w: u32 = 0;
        for (bank.decision) |row| {
            if (row.weight_cum < w) return Error.WeightsNotMonotonic;
            w = row.weight_cum;
        }

        return bank;
    }
};

fn asRecords(comptime T: type, data: []const u8, count: u64, record_size: u32, alignment: u32) Error![]const T {
    if (record_size != @sizeOf(T)) return Error.BadRecordSize;
    if (alignment < @alignOf(T)) return Error.SectionAlignment;
    // El acceso tipado exige que la DIRECCION absoluta este alineada: el offset de la
    // seccion es multiplo de ALIGN, pero el buffer del caller puede empezar en
    // cualquier direccion. El motor usa memoria del allocator o un mmap (alineados);
    // un buffer desalineado se rechaza en vez de hacer un cast inseguro.
    if (@intFromPtr(data.ptr) % @alignOf(T) != 0) return Error.UnalignedBuffer;
    const n: usize = @intCast(count);
    if (data.len != n * @sizeOf(T)) return Error.SectionCountMismatch;
    const ptr: [*]const T = @ptrCast(@alignCast(data.ptr));
    return ptr[0..n];
}

fn readMeta(data: []const u8) schema.Meta {
    return .{
        .schema_version = std.mem.readInt(u32, data[0..4], .little),
        .sample_rate = std.mem.readInt(u32, data[4..8], .little),
        .seed = std.mem.readInt(u64, data[8..16], .little),
        .loop_start = std.mem.readInt(i64, data[16..24], .little),
        .loop_end = std.mem.readInt(i64, data[24..32], .little),
        .node_count = std.mem.readInt(u32, data[32..36], .little),
        .flags = std.mem.readInt(u32, data[36..40], .little),
    };
}

fn alignUp(value: usize, alignment: usize) usize {
    return (value + alignment - 1) & ~(alignment - 1);
}

// ===== pruebas del par escritor + lector (M2) =====

const writer_mod = @import("writer_temp.zig");

fn buildValidBank(buf: []u8) !struct { bytes: []u8, meta: schema.Meta } {
    var w = writer_mod.Writer.init();
    const meta = schema.Meta{
        .schema_version = schema.schema_version,
        .sample_rate = 48000,
        .seed = 0xfeed_face,
        .loop_start = 0,
        .loop_end = 48000,
        .node_count = 2,
        .flags = 0,
    };
    const graph = [_]schema.GraphNode{
        .{ .id = 0, .kind = 0, .input = schema.GraphNode.none, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 },
        .{ .id = 1, .kind = 2, .input = 0, .freq = 0, .cutoff = 0, .q = 0, .gain = 0.5, ._pad = 0 },
    };
    const events = [_]schema.Event{
        .{ .frame = 0, .node = 0, .param = 1, .value = 440, .kind = 0 },
        .{ .frame = 24000, .node = 1, .param = 0, .value = 1, .kind = 0 },
    };
    const automation = [_]schema.Breakpoint{
        .{ .frame = 0, .value = 0, .interp = 1 },
        .{ .frame = 24000, .value = 1, .interp = 1 },
    };
    const decision = [_]schema.DecisionRow{
        .{ .next = 1, .weight_cum = 10, .payload = 0 },
        .{ .next = 0, .weight_cum = 20, .payload = 1 },
    };
    const refs = [_]schema.SampleRef{
        .{ .sample_id = 7, .flags = 0, .offset = 4096, .length = 48000, ._pad = 0 },
    };
    try w.addRecords(.meta, schema.Meta, &.{meta});
    try w.addRecords(.graph, schema.GraphNode, &graph);
    try w.addRecords(.events, schema.Event, &events);
    try w.addRecords(.automation, schema.Breakpoint, &automation);
    try w.addRecords(.decision, schema.DecisionRow, &decision);
    try w.addRecords(.sample_refs, schema.SampleRef, &refs);
    const n = try w.write(buf);
    return .{ .bytes = buf[0..n], .meta = meta };
}

test "el banco escrito y releido conserva los datos (roundtrip)" {
    var buf: [8192]u8 align(64) = undefined;
    const built = try buildValidBank(&buf);
    const bank = try Bank.load(built.bytes);
    try std.testing.expectEqual(@as(u32, 48000), bank.meta.sample_rate);
    try std.testing.expectEqual(@as(u64, 0xfeed_face), bank.meta.seed);
    try std.testing.expectEqual(@as(usize, 2), bank.graph.len);
    try std.testing.expectEqual(@as(usize, 2), bank.events.len);
    try std.testing.expectEqual(@as(i64, 24000), bank.events[1].frame);
    try std.testing.expectEqual(@as(f32, 0.5), bank.graph[1].gain);
    try std.testing.expectEqual(@as(usize, 2), bank.automation.len);
    try std.testing.expectEqual(@as(usize, 2), bank.decision.len);
    try std.testing.expectEqual(@as(u32, 7), bank.sample_refs[0].sample_id);
}

test "los spans apuntan al buffer del caller (zero copy)" {
    var buf: [8192]u8 align(64) = undefined;
    const built = try buildValidBank(&buf);
    const bank = try Bank.load(built.bytes);
    const ptr = @intFromPtr(bank.events.ptr);
    const base = @intFromPtr(bank.bytes.ptr);
    try std.testing.expect(ptr >= base and ptr < base + bank.bytes.len);
}

test "un banco con CRC corrupto se rechaza" {
    var buf: [8192]u8 align(64) = undefined;
    const built = try buildValidBank(&buf);
    var broken = built.bytes;
    broken[broken.len - 1] ^= 0xff;
    try std.testing.expectError(Error.SectionCrcMismatch, Bank.load(broken));
}

test "un banco truncado se rechaza" {
    var buf: [8192]u8 align(64) = undefined;
    const built = try buildValidBank(&buf);
    // el payload declarado ya no cabe: se rechaza por longitud
    try std.testing.expectError(Error.InvalidPayloadLen, Bank.load(built.bytes[0 .. built.bytes.len - 20]));
    // cortar la cabecera: se rechaza por truncamiento
    try std.testing.expectError(Error.Truncated, Bank.load(built.bytes[0..8]));
}

test "un banco con magic invalido se rechaza" {
    var buf: [8192]u8 align(64) = undefined;
    const built = try buildValidBank(&buf);
    var broken = built.bytes;
    broken[0] = 'X';
    try std.testing.expectError(Error.InvalidMagic, Bank.load(broken));
}

test "los eventos no monotonos se rechazan" {
    var w = writer_mod.Writer.init();
    const meta = schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 1, .loop_start = 0, .loop_end = 0, .node_count = 1, .flags = 0 };
    const graph = [_]schema.GraphNode{.{ .id = 0, .kind = 0, .input = schema.GraphNode.none, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 }};
    const events = [_]schema.Event{
        .{ .frame = 100, .node = 0, .param = 0, .value = 1, .kind = 0 },
        .{ .frame = 50, .node = 0, .param = 0, .value = 2, .kind = 0 },
    };
    try w.addRecords(.meta, schema.Meta, &.{meta});
    try w.addRecords(.graph, schema.GraphNode, &graph);
    try w.addRecords(.events, schema.Event, &events);
    var buf: [8192]u8 align(64) = undefined;
    const n = try w.write(&buf);
    try std.testing.expectError(Error.EventsNotMonotonic, Bank.load(buf[0..n]));
}

test "una referencia a un nodo inexistente se rechaza" {
    var w = writer_mod.Writer.init();
    const meta = schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 1, .loop_start = 0, .loop_end = 0, .node_count = 1, .flags = 0 };
    const graph = [_]schema.GraphNode{.{ .id = 0, .kind = 0, .input = schema.GraphNode.none, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 }};
    const events = [_]schema.Event{.{ .frame = 0, .node = 9, .param = 0, .value = 1, .kind = 0 }};
    try w.addRecords(.meta, schema.Meta, &.{meta});
    try w.addRecords(.graph, schema.GraphNode, &graph);
    try w.addRecords(.events, schema.Event, &events);
    var buf: [8192]u8 align(64) = undefined;
    const n = try w.write(&buf);
    try std.testing.expectError(Error.UnknownNode, Bank.load(buf[0..n]));
}

test "un grafo ciclico se rechaza" {
    var w = writer_mod.Writer.init();
    const meta = schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 1, .loop_start = 0, .loop_end = 0, .node_count = 2, .flags = 0 };
    const graph = [_]schema.GraphNode{
        .{ .id = 0, .kind = 0, .input = 1, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 },
        .{ .id = 1, .kind = 0, .input = 0, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 },
    };
    try w.addRecords(.meta, schema.Meta, &.{meta});
    try w.addRecords(.graph, schema.GraphNode, &graph);
    var buf: [8192]u8 align(64) = undefined;
    const n = try w.write(&buf);
    try std.testing.expectError(Error.GraphCycle, Bank.load(buf[0..n]));
}

test "los pesos de decision no monotonos se rechazan" {
    var w = writer_mod.Writer.init();
    const meta = schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 1, .loop_start = 0, .loop_end = 0, .node_count = 1, .flags = 0 };
    const graph = [_]schema.GraphNode{.{ .id = 0, .kind = 0, .input = schema.GraphNode.none, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 }};
    const decision = [_]schema.DecisionRow{
        .{ .next = 0, .weight_cum = 50, .payload = 0 },
        .{ .next = 0, .weight_cum = 10, .payload = 1 },
    };
    try w.addRecords(.meta, schema.Meta, &.{meta});
    try w.addRecords(.graph, schema.GraphNode, &graph);
    try w.addRecords(.decision, schema.DecisionRow, &decision);
    var buf: [8192]u8 align(64) = undefined;
    const n = try w.write(&buf);
    try std.testing.expectError(Error.WeightsNotMonotonic, Bank.load(buf[0..n]));
}
