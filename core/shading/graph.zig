//! Grafo de shader nativo (portado de ExaShader) y generador GLSL 450 para Vulkan.
//! BIG O por frame:
//!   Orden topológico : O(N+E), N ≤ 64 nodos, E ≤ 192 conexiones; cold path al compilar.
//!   Generación GLSL  : O(N+E+S), S = bytes emitidos; cold path en worker dedicado.
//! Memoria: buffers de tamaño fijo; sin asignaciones durante compilación.
const std = @import("std");

pub const library = @embedFile("brdf.glsl");
pub const max_nodes = 64;
pub const max_slots = 3;
pub const max_edges = max_nodes * max_slots;

pub const NodeType = enum {
    output, float, vec3, color, normal, view_dir, light_dir, time, add, mul, mix,
    dot, cross, normalize, sine, noise, fresnel, ggx_d, smith_g,

    pub fn slots(t: NodeType) u8 {
        return switch (t) {
            .float, .vec3, .color, .normal, .view_dir, .light_dir, .time => 0,
            .output, .normalize, .sine, .noise => 1,
            .add, .mul, .dot, .cross, .fresnel, .ggx_d, .smith_g => 2,
            .mix => 3,
        };
    }
};

pub const ValueType = enum { float, vec3 };

/// `value`: constante de float/vec3/color (color ya en espacio lineal);
/// en smith_g, value[1] es la rugosidad.
pub const Node = struct {
    kind: NodeType,
    value: [3]f32 = .{ 0.5, 0.5, 0 },
    in: [max_slots]?u8 = @splat(null),
};

pub const Error = error{ Full, BadNode, BadSlot, Cycle, NoOutput };

pub const Graph = struct {
    nodes: [max_nodes]Node = undefined,
    len: u8 = 0,

    pub fn add(g: *Graph, node: Node) Error!u8 {
        if (g.len == max_nodes) return error.Full;
        g.nodes[g.len] = node;
        g.len += 1;
        return g.len - 1;
    }

    pub fn connect(g: *Graph, from: u8, to: u8, slot: u8) Error!void {
        if (from >= g.len or to >= g.len) return error.BadNode;
        if (slot >= g.nodes[to].kind.slots()) return error.BadSlot;
        g.nodes[to].in[slot] = from;
    }

    /// Kahn con listas de adyacencia planas. O(N+E), sin escanear E por cada nodo.
    fn order(g: *const Graph, out: *[max_nodes]u8) Error![]u8 {
        const none = std.math.maxInt(u16);
        var indegree: [max_nodes]u8 = @splat(0);
        var first_edge: [max_nodes]u16 = @splat(none);
        var edge_to: [max_edges]u8 = undefined;
        var edge_next: [max_edges]u16 = undefined;
        var edge_count: usize = 0;

        for (g.nodes[0..g.len], 0..) |node, target| {
            for (node.in) |source_opt| if (source_opt) |source| {
                if (source >= g.len) return error.BadNode;
                edge_to[edge_count] = @intCast(target);
                edge_next[edge_count] = first_edge[source];
                first_edge[source] = @intCast(edge_count);
                edge_count += 1;
                indegree[target] += 1;
            };
        }

        var queue: [max_nodes]u8 = undefined;
        var tail: usize = 0;
        for (0..g.len) |i| if (indegree[i] == 0) {
            queue[tail] = @intCast(i);
            tail += 1;
        };

        var head: usize = 0;
        var written: usize = 0;
        while (head < tail) : (head += 1) {
            const source = queue[head];
            out[written] = source;
            written += 1;
            var edge = first_edge[source];
            while (edge != none) {
                const target = edge_to[edge];
                indegree[target] -= 1;
                if (indegree[target] == 0) {
                    queue[tail] = target;
                    tail += 1;
                }
                edge = edge_next[edge];
            }
        }
        if (written != g.len) return error.Cycle;
        return out[0..written];
    }

    /// Escribe un fragment shader completo.
    /// O(N+E+S): un pase topológico lineal y S bytes de salida.
    pub fn generate(g: *const Graph, w: *std.Io.Writer) (Error || std.Io.Writer.Error)!void {
        var buf: [max_nodes]u8 = undefined;
        const sorted = try g.order(&buf);
        const out_id = for (g.nodes[0..g.len], 0..) |n, i| {
            if (n.kind == .output) break i;
        } else return error.NoOutput;

        try w.writeAll(
            \\#version 450
            \\layout(location = 0) in vec3 vNormal;
            \\layout(location = 1) in vec3 vViewDir;
            \\layout(location = 0) out vec4 fragColor;
            \\layout(push_constant) uniform Frame { vec3 lightDir; float time; } frame;
            \\
            \\
        );
        try w.writeAll(library);
        try w.writeAll("\nvoid main() {\n");
        var types: [max_nodes]ValueType = undefined;
        for (sorted) |id| {
            const node = g.nodes[id];
            types[id] = typeOf(node, &types);
            try w.print("  {s} n{d} = ", .{ @tagName(types[id]), id });
            try expr(node, types[id], &types, w);
            try w.writeAll(";\n");
        }
        if (types[out_id] == .float)
            try w.print("  fragColor = vec4(vec3(n{d}), 1.0);\n}}\n", .{out_id})
        else
            try w.print("  fragColor = vec4(n{d}, 1.0);\n}}\n", .{out_id});
    }
};

fn typeOf(node: Node, t: *const [max_nodes]ValueType) ValueType {
    const first: ?ValueType = if (node.in[0]) |s| t[s] else null;
    return switch (node.kind) {
        .float, .time, .noise, .dot, .fresnel, .ggx_d, .smith_g => .float,
        .vec3, .color, .normal, .view_dir, .light_dir, .cross => .vec3,
        .normalize, .sine, .mix, .output => first orelse .vec3,
        .add, .mul => blk: {
            const second: ?ValueType = if (node.in[1]) |s| t[s] else null;
            break :blk if (first == .float and second == .float) .float else .vec3;
        },
    };
}

/// Entrada convertida al tipo pedido; `fallback` si no está conectada.
fn arg(node: Node, slot: usize, want: ValueType, fallback: f32, t: *const [max_nodes]ValueType, w: *std.Io.Writer) !void {
    const s = node.in[slot] orelse {
        if (want == .vec3) try w.print("vec3({d:.6})", .{fallback}) else try w.print("{d:.6}", .{fallback});
        return;
    };
    if (t[s] == want) return w.print("n{d}", .{s});
    if (want == .vec3) try w.print("vec3(n{d})", .{s}) else try w.print("n{d}.x", .{s});
}

fn call(name: []const u8, node: Node, wants: []const ValueType, defs: []const f32, t: *const [max_nodes]ValueType, w: *std.Io.Writer) !void {
    try w.print("{s}(", .{name});
    for (wants, defs, 0..) |want, def, i| {
        if (i != 0) try w.writeAll(", ");
        try arg(node, i, want, def, t, w);
    }
}

fn expr(node: Node, ty: ValueType, t: *const [max_nodes]ValueType, w: *std.Io.Writer) !void {
    const v = node.value;
    switch (node.kind) {
        .float => try w.print("{d:.6}", .{v[0]}),
        .vec3, .color => try w.print("vec3({d:.6}, {d:.6}, {d:.6})", .{ v[0], v[1], v[2] }),
        .normal => try w.writeAll("normalize(vNormal)"),
        .view_dir => try w.writeAll("normalize(vViewDir)"),
        .light_dir => try w.writeAll("normalize(frame.lightDir)"),
        .time => try w.writeAll("frame.time"),
        .add, .mul => {
            const d: f32 = if (node.kind == .add) 0 else 1;
            try arg(node, 0, ty, d, t, w);
            try w.writeAll(if (node.kind == .add) " + " else " * ");
            try arg(node, 1, ty, d, t, w);
        },
        .mix => {
            try call("mix", node, &.{ ty, ty, .float }, &.{ 0, 1, 0.5 }, t, w);
            try w.writeAll(")");
        },
        .dot, .cross => {
            try call(@tagName(node.kind), node, &.{ .vec3, .vec3 }, &.{ 0, 0 }, t, w);
            try w.writeAll(")");
        },
        .normalize, .sine => {
            try call(if (node.kind == .sine) "sin" else "normalize", node, &.{ty}, &.{1}, t, w);
            try w.writeAll(")");
        },
        .noise => {
            try call("exaNoise", node, &.{.vec3}, &.{0}, t, w);
            try w.writeAll(")");
        },
        .fresnel, .ggx_d => {
            const fresnel = node.kind == .fresnel;
            try call(if (fresnel) "exaFresnel" else "exaGGXD", node, &.{ .float, .float }, &.{ 1, if (fresnel) 0.04 else 0.5 }, t, w);
            try w.writeAll(")");
        },
        .smith_g => {
            try call("exaSmithG", node, &.{ .float, .float }, &.{ 1, 1 }, t, w);
            try w.print(", {d:.6})", .{v[1]});
        },
        .output => try arg(node, 0, ty, 0, t, w),
    }
}

/// Grafo de ejemplo: color * (N·L).
pub fn demo() Graph {
    var g: Graph = .{};
    const out = g.add(.{ .kind = .output }) catch unreachable;
    const n = g.add(.{ .kind = .normal }) catch unreachable;
    const l = g.add(.{ .kind = .light_dir }) catch unreachable;
    const d = g.add(.{ .kind = .dot }) catch unreachable;
    const c = g.add(.{ .kind = .color, .value = .{ 0.07, 0.35, 1.0 } }) catch unreachable;
    const m = g.add(.{ .kind = .mul }) catch unreachable;
    g.connect(n, d, 0) catch unreachable;
    g.connect(l, d, 1) catch unreachable;
    g.connect(c, m, 0) catch unreachable;
    g.connect(d, m, 1) catch unreachable;
    g.connect(m, out, 0) catch unreachable;
    return g;
}

test "demo genera y ordena dependencias" {
    var buf: [8192]u8 = undefined;
    var w: std.Io.Writer = .fixed(&buf);
    try demo().generate(&w);
    const s = w.buffered();
    try std.testing.expect(std.mem.indexOf(u8, s, "float n3 = dot(n1, n2);") != null);
    try std.testing.expect(std.mem.indexOf(u8, s, "vec3 n5 = n4 * vec3(n3);") != null);
}

test "ciclo y falta de salida" {
    var buf: [8192]u8 = undefined;
    var w: std.Io.Writer = .fixed(&buf);
    var g: Graph = .{};
    try std.testing.expectError(error.NoOutput, g.generate(&w));
    const a = try g.add(.{ .kind = .add });
    try g.connect(a, a, 0);
    try std.testing.expectError(error.Cycle, g.generate(&w));
}

test "grafo lineal máximo conserva orden y se genera" {
    var g: Graph = .{};
    var previous = try g.add(.{ .kind = .float });
    while (g.len < max_nodes - 1) {
        const next = try g.add(.{ .kind = .normalize });
        try g.connect(previous, next, 0);
        previous = next;
    }
    const output = try g.add(.{ .kind = .output });
    try g.connect(previous, output, 0);
    var bytes: [16 * 1024]u8 = undefined;
    var w: std.Io.Writer = .fixed(&bytes);
    try g.generate(&w);
    const source = w.buffered();
    try std.testing.expect(std.mem.indexOf(u8, source, "float n0 = 0.500000;") != null);
    try std.testing.expect(std.mem.indexOf(u8, source, "fragColor = vec4(vec3(n63), 1.0);") != null);
}

test "todos los nodos a stdout para validar" {
    var g = demo();
    for (0..@intFromEnum(NodeType.smith_g) + 1) |i| {
        const kind: NodeType = @enumFromInt(i);
        if (kind != .output) _ = try g.add(.{ .kind = kind });
    }
    var buf: [16384]u8 = undefined;
    var w: std.Io.Writer = .fixed(&buf);
    try g.generate(&w);
    try std.Io.Dir.cwd().writeFile(std.testing.io, .{ .sub_path = "/tmp/all.frag", .data = w.buffered() });
}
