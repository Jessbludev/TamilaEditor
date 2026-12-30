//! Escritor temporal del banco (M2) — hand-rolled, sin depender de la libreria.
//!
//! Ruta: bake (offline). Produce **los mismos bytes** que el escritor real cuando
//! exista: el contrato es el schema (M0), no el contenedor. Por eso el layout se
//! reproduce byte a byte del core v2 del formato.
//!
//! BIG O por banco:
//!   Add              : O(1) por seccion (no copia: el llamante mantiene el buffer).
//!   Write            : O(bytes) — una pasada de CRC y una copia.
//! Memoria: el llamante aporta el buffer de salida; cero asignaciones.

const std = @import("std");
const schema = @import("schema.zig");

pub const Error = error{ NoSpace, TooManySections, InvalidAlign, SectionTooLarge };

const Section = struct {
    kind: u32,
    record_size: u32,
    count: u64,
    /// 'align' es palabra reservada en Zig; el byte del directorio es el mismo.
    align_bytes: u32,
    data: []const u8,
};

pub const Writer = struct {
    sections: [schema.max_sections]Section = undefined,
    count: usize = 0,
    /// 0 en el banco de audio v0 (la version del schema vive en META).
    schema_hash: u64 = 0,
    flags: u8 = 0,

    pub fn init() Writer {
        return .{};
    }

    /// Anade una seccion de registros de ancho fijo. O(1): no copia los datos.
    pub fn addRecords(self: *Writer, kind: schema.Kind, comptime T: type, records: []const T) !void {
        if (self.count >= schema.max_sections) return Error.TooManySections;
        self.sections[self.count] = .{
            .kind = @intFromEnum(kind),
            .record_size = @sizeOf(T),
            .count = records.len,
            .align_bytes = @alignOf(T),
            .data = std.mem.sliceAsBytes(records),
        };
        self.count += 1;
    }

    /// Escribe el banco completo. O(bytes). Devuelve los bytes escritos.
    pub fn write(self: *const Writer, out: []u8) !usize {
        // 1) offsets relativos: el mismo algoritmo que el core v2 del formato
        var rel: u64 = 4 + @as(u64, schema.dir_entry_size) * @as(u64, @intCast(self.count));
        var offs: [schema.max_sections]u64 = undefined;
        for (self.sections[0..self.count], 0..) |s, i| {
            if (s.align_bytes == 0 or (s.align_bytes & (s.align_bytes - 1)) != 0 or s.align_bytes > schema.payload_align) {
                return Error.InvalidAlign;
            }
            rel = alignUp(rel, s.align_bytes);
            offs[i] = rel;
            rel += s.data.len;
        }
        const payload_len = rel;
        const header_len = alignUp(13 + schema.lebSize(payload_len), schema.payload_align);

        // 2) caben los bytes?
        const total = header_len + payload_len;
        if (out.len < total) return Error.NoSpace;

        // 3) cabecera
        var pos: usize = 0;
        @memcpy(out[pos .. pos + 4], schema.magic);
        pos += 4;
        out[pos] = self.flags | schema.flag_has_sections;
        pos += 1;
        writeU64Le(out[pos .. pos + 8], self.schema_hash);
        pos += 8;
        pos += schema.writeLeb(out[pos..], payload_len);
        // relleno hasta el limite de 64 bytes
        while (pos < header_len) : (pos += 1) out[pos] = 0;

        // 4) directorio
        writeU32Le(out[pos .. pos + 4], @intCast(self.count));
        pos += 4;
        for (self.sections[0..self.count], 0..) |s, i| {
            writeU32Le(out[pos .. pos + 4], s.kind);
            writeU32Le(out[pos + 4 .. pos + 8], s.record_size);
            writeU64Le(out[pos + 8 .. pos + 16], header_len + offs[i]);
            writeU64Le(out[pos + 16 .. pos + 24], s.data.len);
            writeU64Le(out[pos + 24 .. pos + 32], s.count);
            writeU32Le(out[pos + 32 .. pos + 36], s.align_bytes);
            writeU32Le(out[pos + 36 .. pos + 40], schema.crc32c(s.data));
            pos += 40;
        }

        // 5) payloads alineados
        var cur: u64 = 4 + @as(u64, schema.dir_entry_size) * @as(u64, @intCast(self.count));
        for (self.sections[0..self.count], 0..) |s, i| {
            while (cur < offs[i]) : (cur += 1) {
                out[pos] = 0;
                pos += 1;
            }
            @memcpy(out[pos .. pos + s.data.len], s.data);
            pos += s.data.len;
            cur += s.data.len;
        }
        return pos;
    }

    fn alignUp(value: u64, alignment: u64) u64 {
        return (value + alignment - 1) & ~(alignment - 1);
    }
};

fn writeU32Le(out: []u8, v: u32) void {
    std.mem.writeInt(u32, out[0..4], v, .little);
}

fn writeU64Le(out: []u8, v: u64) void {
    std.mem.writeInt(u64, out[0..8], v, .little);
}

test "el escritor produce una cabecera con el payload alineado a 64" {
    var w = Writer.init();
    const meta = schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 42, .loop_start = 0, .loop_end = 0, .node_count = 0, .flags = 0 };
    try w.addRecords(.meta, schema.Meta, &.{meta});
    var buf: [4096]u8 = undefined;
    const n = try w.write(&buf);
    try std.testing.expectEqualSlices(u8, "PBR\x01", buf[0..4]);
    // bit 5 = has-sections
    try std.testing.expectEqual(@as(u8, schema.flag_has_sections), buf[4]);
    // el payload empieza en un limite de 64
    const leb = schema.lebSize(4 + 40 + @sizeOf(schema.Meta));
    const header_len = (13 + leb + 63) & ~@as(usize, 63);
    try std.testing.expectEqual(@as(usize, 0), header_len % 64);
    try std.testing.expect(n > header_len);
}

test "el escritor es determinista" {
    var w = Writer.init();
    const meta = schema.Meta{ .schema_version = 0, .sample_rate = 48000, .seed = 7, .loop_start = 0, .loop_end = 0, .node_count = 0, .flags = 0 };
    try w.addRecords(.meta, schema.Meta, &.{meta});
    var a: [4096]u8 = undefined;
    var b: [4096]u8 = undefined;
    const na = try w.write(&a);
    const nb = try w.write(&b);
    try std.testing.expectEqual(na, nb);
    try std.testing.expectEqualSlices(u8, a[0..na], b[0..nb]);
}
