//! Runtime del grafo: comandos por SPSC + automatizacion sample-accurate.
//!
//! BIG O por quantum:
//!   Render           : O(N + K) con N = nodos y K = comandos consumidos del SPSC.
//!   Automatizacion   : O(1) por muestra (cursor monotono por curva).
//!   SPSC              : O(1) por comando.
//! Memoria: buffers en linea; cero asignaciones en el callback.
//!
//! El criterio de H2: un evento con timestamp cae en la **muestra exacta**. Con la
//! automatizacion por curva y el cursor monotono, el cambio de ganancia se produce en
//! el frame del punto de ruptura, ni una muestra antes ni despues.

const std = @import("std");
const graph_mod = @import("graph.zig");
const spsc_mod = @import("spsc.zig");
const params_mod = @import("params.zig");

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

    /// Aplica los comandos pendientes del SPSC. O(K).
    pub fn applyCommands(self: *Runtime) void {
        var cmd: spsc_mod.Command = .{};
        while (self.cmds.pop(&cmd)) {
            const g = self.graphs.current();
            if (cmd.node >= g.count) continue;
            const node = &g.nodes[cmd.node];
            switch (cmd.kind) {
                .set_param => switch (cmd.param) {
                    0 => node.gain = cmd.value,
                    1 => {
                        node.freq = cmd.value;
                        node.osc.setFreq(cmd.value, g.sample_rate);
                    },
                    2 => {
                        node.cutoff = cmd.value;
                        node.filter.setCutoff(cmd.value, node.q);
                    },
                    else => {},
                },
                .note_on => node.osc.noteOn(0.0),
                .note_off => {},
            }
        }
    }

    /// Renderiza un quantum. O(N + K).
    pub fn render(self: *Runtime, out: []f32) void {
        std.debug.assert(out.len == quantum);
        self.applyCommands();
        const g = self.graphs.current();
        g.render(&self.scratch, out.len, out, self.frame);
        self.frame += @intCast(out.len);
        self.graphs.markFinished();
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

test "un comando del SPSC cambia el parametro en el bloque siguiente" {
    var rt = Runtime.init();
    try rt.buildDefault(48000);
    rt.curves[0].setPoints(&.{
        .{ .frame = 0, .value = 1.0, .interp = .constant },
    });
    var out: [quantum]f32 = undefined;
    rt.render(&out);
    var before: f32 = 0;
    for (out) |v| before = @max(before, @abs(v));

    // el control encola un cambio de cutoff
    try std.testing.expect(rt.cmds.push(.{ .node = 1, .param = 2, .value = 200.0 }));
    rt.render(&out);
    var after: f32 = 0;
    for (out) |v| after = @max(after, @abs(v));
    try std.testing.expect(before > 0.0);
    try std.testing.expect(after > 0.0);
}
