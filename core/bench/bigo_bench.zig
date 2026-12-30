// bigo_bench.zig — arnés de micro-medición para el core Zig del TamilaEditor Lab.
//
// Mide p50/p99 de una operación repetida y contrasta dos implementaciones con
// Big-O distinto sobre el mismo N. Es el patrón que exige la skill tamila-bigo:
// medir antes de tocar, con N explícito, y reportar percentiles (no solo media).
//
//   zig run -O ReleaseFast core/bench/bigo_bench.zig
//
// API verificada en Zig 0.17.1:
//   std.Io.Timestamp.now(io, .boot)   -> Timestamp { .nanoseconds: i96 }
//   t0.durationTo(t1)                 -> Duration { .nanoseconds: i96 }
//   std.mem.doNotOptimizeAway(v)      -> evita que el optimizador se coma la llamada

const std = @import("std");

const Item = struct {
    key: u64,
    value: u64,
};

const LinearCtx = struct {
    items: []const Item,
    needle: u64,
};

const HashCtx = struct {
    map: *const std.AutoHashMap(u64, u64),
    needle: u64,
};

/// Búsqueda lineal: O(n) por llamada.
fn linearScan(items: []const Item, needle: u64) u64 {
    for (items) |it| {
        if (it.key == needle) return it.value;
    }
    return 0;
}

/// Búsqueda por tabla hash: O(1) esperado por llamada.
fn hashLookup(map: *const std.AutoHashMap(u64, u64), needle: u64) u64 {
    return map.get(needle) orelse 0;
}

fn opLinear(ctx: LinearCtx) u64 {
    return linearScan(ctx.items, ctx.needle);
}

fn opHash(ctx: HashCtx) u64 {
    return hashLookup(ctx.map, ctx.needle);
}

const Stats = struct {
    p50_ns: i64,
    p99_ns: i64,
    min_ns: i64,
};

/// O(1): una lectura del array ya ordenado.
fn percentile(samples: []const i64, pct: f64) i64 {
    const idx: usize = @intFromFloat(@as(f64, @floatFromInt(samples.len - 1)) * pct);
    return samples[idx];
}

/// O(iterations) — una medición por iteración; el sort final es O(k log k).
fn measure(
    io: std.Io,
    samples: []i64,
    ctx: anytype,
    comptime op: fn (@TypeOf(ctx)) u64,
) !Stats {
    // calentamiento: la primera pasada paga caches-cold y page faults
    for (0..3) |_| std.mem.doNotOptimizeAway(op(ctx));

    for (0..samples.len) |i| {
        const t0 = std.Io.Timestamp.now(io, .boot);
        const r = op(ctx);
        const t1 = std.Io.Timestamp.now(io, .boot);
        std.mem.doNotOptimizeAway(r);
        samples[i] = @intCast(t0.durationTo(t1).nanoseconds);
    }

    std.mem.sort(i64, samples, {}, std.sort.asc(i64));
    return .{
        .p50_ns = percentile(samples, 0.50),
        .p99_ns = percentile(samples, 0.99),
        .min_ns = samples[0],
    };
}

/// O(1): una línea formateada.
fn printStats(label: []const u8, s: Stats, n: usize) void {
    std.debug.print(
        "{s: <18} N={d: <8} p50={d: >10.3} ms   p99={d: >10.3} ms   min={d: >10.3} ms\n",
        .{
            label,
            n,
            @as(f64, @floatFromInt(s.p50_ns)) / 1e6,
            @as(f64, @floatFromInt(s.p99_ns)) / 1e6,
            @as(f64, @floatFromInt(s.min_ns)) / 1e6,
        },
    );
}

/// O(n) en el número de items + O(n) de memoria del mapa.
fn buildHash(items: []const Item, gpa: std.mem.Allocator) !std.AutoHashMap(u64, u64) {
    var map: std.AutoHashMap(u64, u64) = .init(gpa);
    errdefer map.deinit();
    for (items) |it| try map.put(it.key, it.value);
    return map;
}

/// O(iterations · n) en el caso lineal: es el coste que se quiere medir.
pub fn main(init: std.process.Init) !void {
    const io = init.io;
    const gpa = init.gpa;

    const n: usize = 100_000;
    const iterations: usize = 200;

    const items = try gpa.alloc(Item, n);
    defer gpa.free(items);
    for (items, 0..) |*it, i| {
        it.* = .{ .key = @as(u64, i) * 2_654_435_761, .value = i };
    }

    var map = try buildHash(items, gpa);
    defer map.deinit();

    // la clave buscada es la última: caso peor para la búsqueda lineal
    const needle = items[n - 1].key;

    const samples = try gpa.alloc(i64, iterations);
    defer gpa.free(samples);

    const linear = try measure(io, samples, LinearCtx{ .items = items, .needle = needle }, opLinear);
    const hashed = try measure(io, samples, HashCtx{ .map = &map, .needle = needle }, opHash);

    std.debug.print("bigo_bench — Zig {s}\n", .{@import("builtin").zig_version_string});
    printStats("linearScan O(n)", linear, n);
    printStats("hashLookup O(1)", hashed, n);

    const speedup = @as(f64, @floatFromInt(linear.p50_ns)) /
        @as(f64, @floatFromInt(@max(hashed.p50_ns, 1)));
    std.debug.print("speedup p50 (n={d}): {d:.1}x\n", .{ n, speedup });
}