//! Lector del banco: valida fail-closed y expone spans zero-copy.
//!
//! Ruta: control. El hilo de audio nunca parsea: recibe spans.
//! El contenedor (cabecera, directorio, limites, solape, CRC32C) lo valida Kati; aqui
//! solo viven las invariantes de dominio. No hay un segundo parser que mantener.
//!
//! BIG O por carga: O(S^2 + bytes + E + A + G + D), S <= 64 secciones.
//! Memoria: cero asignaciones. `bytes` debe vivir mientras se use el Bank y estar
//! alineado a 8 (mmap, memoria compartida o `align(64)` lo cumplen).

const std = @import("std");
const kati = @import("kati");
const schema = @import("schema.zig");

pub const Error = kati.Error || error{
    SectionMissing,
    SectionDuplicated,
    BadRecordSize,
    BadSchemaVersion,
    EventsNotMonotonic,
    AutomationNotMonotonic,
    UnknownNode,
    NodeIdNotDense,
    GraphCycle,
    WeightsNotMonotonic,
    InvalidValue,
    UnalignedBuffer,
};

pub const Bank = struct {
    /// El buffer del caller (el banco entero).
    bytes: []const u8,
    meta: schema.Meta,
    graph: []const schema.GraphNode,
    events: []const schema.Event,
    automation: []const schema.Breakpoint,
    decision: []const schema.DecisionRow,
    sample_refs: []const schema.SampleRef,

    pub fn load(bytes: []const u8) Error!Bank {
        const dir = try kati.sectionsRead(bytes);
        try kati.sectionsValidate(bytes, dir, &.{}, false);

        var metas: ?[]const schema.Meta = null;
        var graph: ?[]const schema.GraphNode = null;
        var events: ?[]const schema.Event = null;
        var automation: ?[]const schema.Breakpoint = null;
        var decision: ?[]const schema.DecisionRow = null;
        var refs: ?[]const schema.SampleRef = null;

        for (dir.items[0..dir.count]) |s| {
            const kind = std.enums.fromInt(schema.Kind, s.kind) orelse continue; // futura: se salta
            switch (kind) {
                .meta => try take(schema.Meta, &metas, bytes, s),
                .graph => try take(schema.GraphNode, &graph, bytes, s),
                .events => try take(schema.Event, &events, bytes, s),
                .automation => try take(schema.Breakpoint, &automation, bytes, s),
                .decision => try take(schema.DecisionRow, &decision, bytes, s),
                .sample_refs => try take(schema.SampleRef, &refs, bytes, s),
            }
        }

        const m = metas orelse return error.SectionMissing;
        if (m.len != 1) return error.SectionCountMismatch;
        const bank = Bank{
            .bytes = bytes,
            .meta = m[0],
            .graph = graph orelse return error.SectionMissing,
            .events = events orelse &.{},
            .automation = automation orelse &.{},
            .decision = decision orelse &.{},
            .sample_refs = refs orelse &.{},
        };
        try bank.check();
        return bank;
    }

    fn check(bank: Bank) Error!void {
        if (bank.meta.schema_version != schema.schema_version) return error.BadSchemaVersion;
        if (bank.meta.node_count != bank.graph.len) return error.InvalidValue;

        // Nodos densos y en orden topologico (input < id): aciclico, y el render
        // lineal nunca lee un buffer que aun no se ha escrito.
        for (bank.graph, 0..) |node, i| {
            if (node.id != i) return error.NodeIdNotDense;
            if (node.kind > 2) return error.InvalidValue;
            if (node.input == schema.GraphNode.none) {
                if (node.kind != 0) return error.InvalidValue; // filtro y ganancia leen de alguien
            } else {
                if (node.kind == 0) return error.InvalidValue;
                if (node.input >= bank.graph.len) return error.UnknownNode;
                if (node.input >= i) return error.GraphCycle;
            }
            for ([_]f32{ node.freq, node.cutoff, node.q, node.gain }) |v| {
                if (!std.math.isFinite(v)) return error.InvalidValue;
            }
        }

        var prev: i64 = 0;
        for (bank.events) |ev| {
            if (ev.frame < 0) return error.InvalidValue;
            if (ev.frame < prev) return error.EventsNotMonotonic;
            prev = ev.frame;
            if (ev.node >= bank.graph.len) return error.UnknownNode;
            if (ev.param > 2 or ev.kind > 2 or !std.math.isFinite(ev.value)) return error.InvalidValue;
        }
        prev = std.math.minInt(i64);
        for (bank.automation) |bp| {
            if (bp.frame < prev) return error.AutomationNotMonotonic;
            prev = bp.frame;
        }
        var w: u32 = 0;
        for (bank.decision) |row| {
            if (row.weight_cum < w) return error.WeightsNotMonotonic;
            w = row.weight_cum;
        }
    }
};

fn take(comptime T: type, slot: *?[]const T, bytes: []const u8, s: kati.section.Section) Error!void {
    if (slot.* != null) return error.SectionDuplicated;
    if (s.record_size != @sizeOf(T)) return error.BadRecordSize;
    if (s.alignment < @alignOf(T)) return error.SectionAlignment;
    // validate() ya garantizo offset/size dentro del buffer y count * record_size == size.
    const data = bytes[@intCast(s.offset)..][0..@intCast(s.size)];
    if (@intFromPtr(data.ptr) % @alignOf(T) != 0) return error.UnalignedBuffer;
    const ptr: [*]const T = @ptrCast(@alignCast(data.ptr));
    slot.* = ptr[0..@intCast(s.count)];
}

// ===== pruebas del par escritor + lector (M2) =====

const writer = @import("writer.zig");

fn buildValidBank(buf: []u8) !struct { bytes: []u8, meta: schema.Meta } {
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
    const n = try writer.write(buf, .{ .meta = meta, .graph = &graph, .events = &events, .automation = &automation, .decision = &decision, .sample_refs = &refs });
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
    try std.testing.expectError(error.InvalidHeader, Bank.load(built.bytes[0 .. built.bytes.len - 20]));
    // cortar la cabecera: se rechaza por truncamiento
    try std.testing.expectError(Error.Truncated, Bank.load(built.bytes[0..8]));
}

test "un banco con magic invalido se rechaza" {
    var buf: [8192]u8 align(64) = undefined;
    const built = try buildValidBank(&buf);
    var broken = built.bytes;
    broken[0] = 'X';
    try std.testing.expectError(error.InvalidMagic, Bank.load(broken));
}

test "los eventos no monotonos se rechazan" {
    const meta = schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 1, .loop_start = 0, .loop_end = 0, .node_count = 1, .flags = 0 };
    const graph = [_]schema.GraphNode{.{ .id = 0, .kind = 0, .input = schema.GraphNode.none, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 }};
    const events = [_]schema.Event{
        .{ .frame = 100, .node = 0, .param = 0, .value = 1, .kind = 0 },
        .{ .frame = 50, .node = 0, .param = 0, .value = 2, .kind = 0 },
    };
    var buf: [8192]u8 align(64) = undefined;
    const n = try writer.write(&buf, .{ .meta = meta, .graph = &graph, .events = &events });
    try std.testing.expectError(Error.EventsNotMonotonic, Bank.load(buf[0..n]));
}

test "una referencia a un nodo inexistente se rechaza" {
    const meta = schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 1, .loop_start = 0, .loop_end = 0, .node_count = 1, .flags = 0 };
    const graph = [_]schema.GraphNode{.{ .id = 0, .kind = 0, .input = schema.GraphNode.none, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 }};
    const events = [_]schema.Event{.{ .frame = 0, .node = 9, .param = 0, .value = 1, .kind = 0 }};
    var buf: [8192]u8 align(64) = undefined;
    const n = try writer.write(&buf, .{ .meta = meta, .graph = &graph, .events = &events });
    try std.testing.expectError(Error.UnknownNode, Bank.load(buf[0..n]));
}

test "un grafo ciclico se rechaza" {
    const meta = schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 1, .loop_start = 0, .loop_end = 0, .node_count = 2, .flags = 0 };
    const graph = [_]schema.GraphNode{
        .{ .id = 0, .kind = 2, .input = 1, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 },
        .{ .id = 1, .kind = 2, .input = 0, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 },
    };
    var buf: [8192]u8 align(64) = undefined;
    const n = try writer.write(&buf, .{ .meta = meta, .graph = &graph });
    try std.testing.expectError(Error.GraphCycle, Bank.load(buf[0..n]));
}

test "los pesos de decision no monotonos se rechazan" {
    const meta = schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 1, .loop_start = 0, .loop_end = 0, .node_count = 1, .flags = 0 };
    const graph = [_]schema.GraphNode{.{ .id = 0, .kind = 0, .input = schema.GraphNode.none, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 }};
    const decision = [_]schema.DecisionRow{
        .{ .next = 0, .weight_cum = 50, .payload = 0 },
        .{ .next = 0, .weight_cum = 10, .payload = 1 },
    };
    var buf: [8192]u8 align(64) = undefined;
    const n = try writer.write(&buf, .{ .meta = meta, .graph = &graph, .decision = &decision });
    try std.testing.expectError(Error.WeightsNotMonotonic, Bank.load(buf[0..n]));
}

test "el escritor Kati reproduce el golden M0 byte a byte" {
    var buf: [8192]u8 align(64) = undefined;
    const built = try buildValidBank(&buf);
    try std.testing.expectEqual(@as(usize, 544), built.bytes.len);
    try std.testing.expectEqual(@as(u32, 0xf509217e), kati.crc.crc32c(built.bytes));
}

test "un banco desalineado se rechaza" {
    var buf: [8192]u8 align(64) = undefined;
    const built = try buildValidBank(&buf);
    var shifted: [8192]u8 align(64) = undefined;
    @memcpy(shifted[1..][0..built.bytes.len], built.bytes);
    try std.testing.expectError(error.UnalignedBuffer, Bank.load(shifted[1..][0..built.bytes.len]));
}

test "ningun byte mutado rompe la carga" {
    var buf: [8192]u8 align(64) = undefined;
    const built = try buildValidBank(&buf);
    var bad: [544]u8 align(64) = undefined;
    var prng = std.Random.DefaultPrng.init(7);
    const rnd = prng.random();
    for (0..20_000) |_| {
        @memcpy(&bad, built.bytes);
        for (0..1 + rnd.uintLessThan(usize, 6)) |_| bad[rnd.uintLessThan(usize, bad.len)] = rnd.int(u8);
        _ = Bank.load(&bad) catch continue;
    }
}
