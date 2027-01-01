//! Runtime del grafo: comandos por SPSC + automatizacion sample-accurate.
//!
//! BIG O por quantum:
//!   Render           : O(N * Q + K): Q = muestras, K = comandos y eventos del bloque.
//!   Automatizacion   : O(1) por muestra (cursor monotono por curva).
//!   SPSC              : O(1) por comando.
//! Memoria: buffers en linea; cero asignaciones en el callback.
//!
//! Los eventos del banco con timestamp caen en la **muestra exacta**. Los comandos SPSC
//! se consumen en FIFO al inicio del quantum que drena la cola; `Command.frame` es
//! metadato y no agenda una muestra del callback.

const std = @import("std");
const graph_mod = @import("graph.zig");
const spsc_mod = @import("spsc.zig");
const params_mod = @import("params.zig");
const reader = @import("bank/reader.zig");

pub const quantum: usize = 128;
pub const cmd_capacity: usize = 1024;
pub const n_curves: usize = 8;

pub const Runtime = struct {
    graphs: graph_mod.GraphSet = graph_mod.GraphSet.init(),
    cmds: spsc_mod.Spsc(cmd_capacity) = spsc_mod.Spsc(cmd_capacity).init(),
    /// Store de curvas: direcciones estables (el grafo las referencia por puntero).
    curves: [n_curves]params_mod.Curve = undefined,
    frame: i64 = 0,
    scratch: [graph_mod.max_nodes * quantum]f32 = undefined,

    pub fn init() Runtime {
        var self = Runtime{};
        for (&self.curves) |*c| c.* = .{};
        return self;
    }

    /// Construye la version inicial del grafo (hilo de control). O(N).
    pub fn buildDefault(self: *Runtime, sample_rate: f32) !void {
        const g = self.graphs.editable() orelse return error.NoFreeSlot;
        g.clear();
        g.sample_rate = sample_rate;
        const src = g.addNode(.source, graph_mod.NONE);
        g.nodes[src].freq = 440;
        g.nodes[src].shape = .saw;
        const flt = g.addNode(.filter, src);
        g.nodes[flt].cutoff = 1000;
        const gain = g.addNode(.gain, flt);
        g.nodes[gain].gain_curve = &self.curves[0];
        g.out = gain;
        g.prepare();
        self.graphs.publish();
    }

    /// Publica el grafo y los eventos de un banco ya validado (hilo de control).
    /// Los eventos NO se copian: `bank.bytes` debe vivir hasta que otra version sea
    /// adoptada (`adopted()`). `error.Busy`: reintentar tras el siguiente bloque.
    pub fn loadBank(self: *Runtime, bank: reader.Bank) error{ Busy, BadGraph }!void {
        if (bank.graph.len == 0 or bank.graph.len > graph_mod.max_nodes or bank.meta.sample_rate == 0) return error.BadGraph;
        const g = self.graphs.editable() orelse return error.Busy;
        g.clear();
        g.sample_rate = @floatFromInt(bank.meta.sample_rate);
        for (bank.graph) |n| {
            const id = g.addNode(@fromBackingInt(@intCast(n.kind)), n.input);
            const node = &g.nodes[id];
            node.freq = n.freq;
            node.cutoff = n.cutoff;
            node.q = n.q;
            node.gain = n.gain;
        }
        g.out = @intCast(g.count - 1);
        g.events = bank.events;
        g.prepare();
        self.graphs.publish();
    }

    /// true cuando el hilo de audio ya usa la ultima version publicada.
    pub fn adopted(self: *Runtime) bool {
        return self.graphs.active.load(.acquire) == self.graphs.finished.load(.acquire);
    }

    /// O(1). Comun a comandos en vivo y eventos del banco.
    fn apply(g: *graph_mod.Graph, id: u32, kind: spsc_mod.Command.Kind, param: u32, value: f32) void {
        if (id >= g.count) return;
        const node = &g.nodes[id];
        switch (kind) {
            .set_param => switch (param) {
                0 => node.gain = value,
                1 => if (node.kind == .source) {
                    node.freq = value;
                    node.osc.setFreq(value, g.sample_rate);
                },
                2 => if (node.kind == .filter) {
                    node.cutoff = value;
                    node.filter.setCutoff(value, node.q);
                },
                else => {},
            },
            .note_on => if (node.kind == .source) node.osc.noteOn(0.0),
            .note_off => {},
        }
    }

    /// Renderiza un quantum, partiendolo en los frames de los eventos para que cada
    /// uno caiga en su muestra exacta. O(N * Q + K).
    pub fn render(self: *Runtime, out: []f32) void {
        std.debug.assert(out.len == quantum);
        const slot = self.graphs.acquire();
        defer self.graphs.release(slot);
        const g = &self.graphs.slots[slot];

        var cmd: spsc_mod.Command = .{};
        while (self.cmds.pop(&cmd)) apply(g, cmd.node, cmd.kind, cmd.param, cmd.value);

        if (g.start == null) g.start = self.frame;
        var done: usize = 0;
        while (done < out.len) {
            const now = self.frame + @as(i64, @intCast(done)) - g.start.?;
            while (g.cursor < g.events.len and g.events[g.cursor].frame <= now) : (g.cursor += 1) {
                const ev = g.events[g.cursor];
                apply(g, ev.node, @fromBackingInt(@intCast(ev.kind)), ev.param, ev.value);
            }
            var n: usize = out.len - done;
            if (g.cursor < g.events.len) n = @intCast(@min(@as(i64, @intCast(n)), g.events[g.cursor].frame - now));
            g.render(&self.scratch, n, out[done..][0..n], self.frame + @as(i64, @intCast(done)));
            done += n;
        }
        self.frame += @intCast(out.len);
    }
};

test "un cambio de automatizacion cae en la muestra exacta" {
    var rt = Runtime.init();
    try rt.buildDefault(48000);
    rt.curves[0].setPoints(&.{
        .{ .frame = 100, .value = 0.0, .interp = .constant },
        .{ .frame = 100, .value = 1.0, .interp = .constant },
    });
    var out: [quantum]f32 = undefined;
    rt.render(&out);
    // antes del frame 100: silencio (la ganancia es 0)
    for (out[0..100]) |v| try std.testing.expectApproxEqAbs(0.0, v, 1e-9);
    // desde el frame 100: la senal con ganancia 1
    try std.testing.expect(@abs(out[100]) > 0.05);
    try std.testing.expect(@abs(out[127]) > 0.05);
}

test "el runtime es determinista" {
    var a = Runtime.init();
    try a.buildDefault(48000);
    var b = Runtime.init();
    try b.buildDefault(48000);
    var oa: [quantum]f32 = undefined;
    var ob: [quantum]f32 = undefined;
    a.render(&oa);
    b.render(&ob);
    for (oa, ob) |x, y| try std.testing.expectEqual(x, y);
}

test "Command.frame no retrasa el comando hasta el frame solicitado" {
    var rt = Runtime.init();
    try rt.buildDefault(48000);
    rt.curves[0].setPoints(&.{
        .{ .frame = 0, .value = 1.0, .interp = .constant },
    });
    var out: [quantum]f32 = undefined;
    rt.render(&out);
    var before: f32 = 0;
    for (out) |v| before = @max(before, @abs(v));

    // Aunque la marca queda dos quantums por delante, el comando se aplica al drenar la cola.
    const requested_frame = rt.frame + @as(i64, @intCast(quantum * 2));
    try std.testing.expect(rt.cmds.push(.{ .frame = requested_frame, .node = 1, .param = 2, .value = 200.0 }));
    rt.render(&out);
    try std.testing.expectEqual(@as(f32, 200.0), rt.graphs.current().nodes[1].cutoff);
    var after: f32 = 0;
    for (out) |v| after = @max(after, @abs(v));
    try std.testing.expect(before > 0.0);
    try std.testing.expect(after > 0.0);
}
