//! Grafo de nodos del runtime con swap atomico de version en la frontera de bloque.
//!
//! BIG O por quantum:
//!   Render de cadena : O(N) con N = nodos de la version publicada.
//!   Swap de version  : O(1) — un indice atomico; se aplica en el borde del bloque.
//!   Busqueda de nodo  : O(1) — array denso por id (nunca un mapa).
//!   Comando SPSC      : O(1) por comando.
//! Memoria: dos slots de grafo en linea; cero asignaciones en el callback; sin frees:
//! el hilo de control solo edita el slot que el hilo de audio no esta usando.
//!
//! H2 usa una **cadena lineal** (cada nodo toma su entrada de un solo nodo). El fan-out
//! con buses multiples llega con H4; la frontera del modulo ya admite mas de una
//! entrada sin cambiar el contrato.
//!
//! Invariante del swap: el hilo de audio **lee la version una vez al principio del
//! bloque** y no la vuelve a mirar hasta el siguiente: por eso un cambio estructural
//! se oye en el bloque siguiente, nunca a mitad de bloque.

const std = @import("std");
const polyblep = @import("dsp/polyblep.zig");
const svfmod = @import("dsp/svf.zig");
const params_mod = @import("params.zig");
const schema = @import("bank/schema.zig");

pub const NONE: u32 = 0xffff_ffff;
pub const max_nodes: usize = 8;

pub const NodeKind = enum {
    source,
    filter,
    gain,
};

pub const Node = struct {
    kind: NodeKind = .gain,
    /// Nodo cuya salida entra aqui (NONE = es una fuente).
    input: u32 = NONE,
    freq: f32 = 440.0,
    cutoff: f32 = 1000.0,
    q: f32 = 0.7071067811865476,
    gain: f32 = 1.0,
    /// Curva de automatizacion de la ganancia (opcional). La direccion es estable: la
    /// curva vive en el store del runtime, no en el grafo (que se reemplaza al swap).
    gain_curve: ?*params_mod.Curve = null,
    shape: polyblep.Shape = .saw,
    /// Estado vivo del nodo: lo escribe su dueno (el hilo de audio).
    osc: polyblep.Osc = undefined,
    filter: svfmod.Svf = undefined,
};

pub const Graph = struct {
    nodes: [max_nodes]Node = undefined,
    count: usize = 0,
    /// Indice del nodo de salida (el ultimo de la cadena).
    out: u32 = 0,
    sample_rate: f32 = 48000.0,
    /// Eventos del banco (span zero-copy, frames relativos al inicio de esta version).
    /// Viajan con el grafo para que el swap los publique a la vez.
    events: []const schema.Event = &.{},
    /// Estado del hilo de audio.
    cursor: usize = 0,
    start: ?i64 = null,

    pub fn clear(self: *Graph) void {
        self.count = 0;
        self.events = &.{};
        self.cursor = 0;
        self.start = null;
    }

    /// Anade un nodo y devuelve su id. O(1).
    pub fn addNode(self: *Graph, kind: NodeKind, input: u32) u32 {
        const id = self.count;
        std.debug.assert(id < max_nodes);
        self.nodes[id] = .{ .kind = kind, .input = input };
        self.count += 1;
        return @intCast(id);
    }

    /// Prepara el estado vivo de los nodos. Ruta: control. O(N).
    pub fn prepare(self: *Graph) void {
        for (self.nodes[0..self.count]) |*n| {
            switch (n.kind) {
                .source => {
                    n.osc = polyblep.Osc.init(self.sample_rate, n.freq, n.shape);
                    n.osc.noteOn(0.0);
                },
                .filter => {
                    n.filter = svfmod.Svf.init(self.sample_rate, .lowpass, .per_sample);
                    n.filter.setCutoff(n.cutoff, n.q);
                    n.filter.snapToTarget();
                },
                .gain => {},
            }
        }
    }

    /// Renderiza la cadena. O(N) con N = nodos. scratch necesita count * frames floats.
    pub fn render(self: *Graph, scratch: []f32, frames: usize, out: []f32, frame_base: i64) void {
        std.debug.assert(scratch.len >= self.count * frames);
        for (self.nodes[0..self.count], 0..) |*node, i| {
            const buf = scratch[i * frames .. (i + 1) * frames];
            switch (node.kind) {
                .source => for (buf) |*o| {
                    o.* = @floatCast(node.osc.next());
                },
                .filter => {
                    const in_buf = scratch[@as(usize, node.input) * frames ..][0..frames];
                    node.filter.prepareBlock(@intCast(frames));
                    for (in_buf, buf) |x, *o| {
                        o.* = @floatCast(node.filter.process(x));
                    }
                },
                .gain => {
                    const in_buf = scratch[@as(usize, node.input) * frames ..][0..frames];
                    if (node.gain_curve) |curve| {
                        for (in_buf, buf, 0..) |x, *o, k| {
                            o.* = x * curve.valueAt(frame_base + @as(i64, @intCast(k)));
                        }
                    } else {
                        for (in_buf, buf) |x, *o| {
                            o.* = x * node.gain;
                        }
                    }
                },
            }
        }
        const src = scratch[@as(usize, self.out) * frames ..][0..frames];
        @memcpy(out, src);
    }
};

/// Dos slots y un indice atomico: el hilo de control edita el slot libre y publica;
/// el hilo de audio lee la version al principio del bloque. Sin frees, sin hazards.
pub const GraphSet = struct {
    slots: [2]Graph = .{ .{}, .{} },
    /// Version vigente (la que el hilo de audio leera al empezar el bloque).
    active: std.atomic.Value(usize) = std.atomic.Value(usize).init(0),
    /// Slot que el hilo de audio termino de renderizar.
    finished: std.atomic.Value(usize) = std.atomic.Value(usize).init(0),

    pub fn init() GraphSet {
        return .{};
    }

    /// Slot libre para el hilo de control; null mientras el hilo de audio no haya
    /// adoptado la ultima version publicada (podria estar leyendo la anterior). O(1).
    pub fn editable(self: *GraphSet) ?*Graph {
        const act = self.active.load(.acquire);
        if (act != self.finished.load(.acquire)) return null;
        return &self.slots[1 - act];
    }

    /// Publica la version editada. Solo hilo de control. O(1).
    pub fn publish(self: *GraphSet) void {
        const act = self.active.load(.acquire);
        self.active.store(1 - act, .release);
    }

    /// Version vigente para el hilo de audio. O(1).
    pub fn current(self: *GraphSet) *Graph {
        return &self.slots[self.active.load(.acquire)];
    }

    /// El hilo de audio toma un indice al empezar el bloque y lo devuelve al acabar.
    pub fn acquire(self: *GraphSet) usize {
        return self.active.load(.acquire);
    }

    pub fn release(self: *GraphSet, slot: usize) void {
        self.finished.store(slot, .release);
    }
};

test "el swap de version se aplica en la frontera de bloque" {
    var set = GraphSet.init();
    // version 1: fuente a 440 Hz
    {
        const g = set.editable().?;
        g.clear();
        g.sample_rate = 48000;
        const src = g.addNode(.source, NONE);
        g.nodes[src].freq = 440;
        g.out = src;
        g.prepare();
        set.publish();
    }
    // el hilo de audio toma la version al empezar el bloque
    const g_active = set.current();
    try std.testing.expectEqual(@as(usize, 1), g_active.count);
    try std.testing.expectApproxEqAbs(440.0, g_active.nodes[0].freq, 1e-6);

    // sin adoptar la version 1, el control no puede tocar el slot en uso
    try std.testing.expect(set.editable() == null);
    set.release(set.acquire());

    // el control edita la otra version y publica
    {
        const g = set.editable().?;
        g.clear();
        g.sample_rate = 48000;
        const src = g.addNode(.source, NONE);
        g.nodes[src].freq = 880;
        g.out = src;
        g.prepare();
        set.publish();
    }
    // la version nueva esta publicada, pero el bloque en curso sigue con la vieja
    try std.testing.expectApproxEqAbs(880.0, set.current().nodes[0].freq, 1e-6);
    try std.testing.expectApproxEqAbs(440.0, g_active.nodes[0].freq, 1e-6);
}

test "el grafo renderiza la cadena fuente -> filtro -> ganancia" {
    var g = Graph{ .sample_rate = 48000 };
    const src = g.addNode(.source, NONE);
    g.nodes[src].freq = 440;
    const flt = g.addNode(.filter, src);
    g.nodes[flt].cutoff = 2000;
    const gain = g.addNode(.gain, flt);
    g.nodes[gain].gain = 0.5;
    g.out = gain;
    g.prepare();

    var scratch: [8 * 128]f32 = undefined;
    var out: [128]f32 = undefined;
    g.render(&scratch, out.len, &out, 0);
    // hay senal y la ganancia esta aplicada
    var peak: f32 = 0;
    for (out) |v| peak = @max(peak, @abs(v));
    try std.testing.expect(peak > 0.1);
}

test "publicar a mitad de bloque no entrega al control el slot en uso" {
    var set = GraphSet.init();
    set.editable().?.clear();
    const playing = set.acquire(); // bloque en curso
    set.publish();
    try std.testing.expect(set.editable() == null);
    set.release(playing);
    try std.testing.expect(set.editable() == null);
    set.release(set.acquire()); // bloque siguiente: adopta la nueva
    try std.testing.expect(set.editable().? == &set.slots[playing]);
}
