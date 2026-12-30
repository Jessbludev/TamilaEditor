//! Arnés de medición del callback de audio — proposed `core/bench/audio_bench.zig`.
//!
//! Ruta: control/bake (arnés; nunca en el callback del motor).
//! Qué mide: p50/p99 por quantum del módulo aislado y de la cadena
//! oscilador→filtro→mezcla con N = 64 voces × 128 frames @ 48 kHz;
//! asignaciones por bloque; y el coste de las trampas conocidas
//! (`tan()` por muestra, fase en f32, denormales sin FTZ/DAZ).
//!
//! BIG O por quantum:
//!   Arnés            : O(K) por iteración con K = voces (64); 1 medición por quantum.
//!   Escenario       : O(V + V·Q) con V = voces (64) y Q = 128 frames.
//! Memoria: pools fijos del arnés; cero asignaciones en el bucle medido.

const std = @import("std");
const polyblep = @import("../audio/dsp/polyblep.zig");
const svfmod = @import("../audio/dsp/svf.zig");
const engine_mod = @import("../audio/engine.zig");
const fft_mod = @import("../audio/dsp/fft.zig");
const runtime_mod = @import("../audio/runtime.zig");
const spsc_mod = @import("../audio/spsc.zig");

const sr: f32 = 48000.0;
const quantum: usize = 128;
const n_voices: usize = 64;
const iters: usize = 20000;

/// Allocador que cuenta asignaciones: el gate de audio exige 0 por callback.
const CountAlloc = struct {
    base: std.mem.Allocator,
    allocs: usize = 0,
    frees: usize = 0,

    fn allocFn(ctx: *anyopaque, len: usize, alignment: std.mem.Alignment, ret_addr: usize) ?[*]u8 {
        const self: *CountAlloc = @ptrCast(@alignCast(ctx));
        self.allocs += 1;
        return self.base.vtable.alloc(self.base.ptr, len, alignment, ret_addr);
    }
    fn resizeFn(ctx: *anyopaque, memory: []u8, alignment: std.mem.Alignment, new_len: usize, ret_addr: usize) bool {
        const self: *CountAlloc = @ptrCast(@alignCast(ctx));
        return self.base.vtable.resize(self.base.ptr, memory, alignment, new_len, ret_addr);
    }
    fn remapFn(ctx: *anyopaque, memory: []u8, alignment: std.mem.Alignment, new_len: usize, ret_addr: usize) ?[*]u8 {
        const self: *CountAlloc = @ptrCast(@alignCast(ctx));
        return self.base.vtable.remap(self.base.ptr, memory, alignment, new_len, ret_addr);
    }
    fn freeFn(ctx: *anyopaque, memory: []u8, alignment: std.mem.Alignment, ret_addr: usize) void {
        const self: *CountAlloc = @ptrCast(@alignCast(ctx));
        self.frees += 1;
        self.base.vtable.free(self.base.ptr, memory, alignment, ret_addr);
    }
    fn allocator(self: *CountAlloc) std.mem.Allocator {
        return .{ .ptr = self, .vtable = &.{
            .alloc = allocFn,
            .resize = resizeFn,
            .remap = remapFn,
            .free = freeFn,
        } };
    }
};

/// Activa o desactiva FTZ/DAZ (MXCSR en x86-64). O(1).
fn setFtzDx(on: bool) void {
    if (@import("builtin").cpu.arch != .x86_64) return;
    var mxcsr: u32 = 0x1f80;
    asm volatile ("stmxcsr (%[p])" : : [p] "r" (&mxcsr) : .{ .memory = true });
    const ftz: u32 = 0x8000;
    const daz: u32 = 0x0040;
    if (on) mxcsr |= ftz | daz else mxcsr &= ~(ftz | daz);
    asm volatile ("ldmxcsr (%[p])" : : [p] "r" (&mxcsr) : .{ .memory = true });
}

const Voice = struct {
    osc: polyblep.Osc,
    filter: svfmod.Svf,
    legacy_phase: f64 = 0.0,
    legacy_inc: f64 = 0.0,
    trap_phase_f32: f32 = 0.0,
    trap_inc_f32: f32 = 0.0,
};

const Ctx = struct {
    voices: []Voice,
    buf: []f64,
    checksum: f64 = 0.0,
};

const OscMode = enum { legacy, poly, trap_f32_phase, none };
const FiltMode = enum { none, filter, trap_tan_per_sample };

/// Renderiza un quantum completo: 64 voces × 128 frames, mezcla en f64.
/// O(V + V·Q) con V = 64 voces y Q = 128 frames.
fn renderQuantum(c: *Ctx, comptime om: OscMode, comptime fm: FiltMode) u64 {
    var acc: f64 = 0.0;
    for (c.voices) |*vo| {
        switch (om) {
            .legacy => for (c.buf) |*o| {
                o.* = 2.0 * vo.legacy_phase - 1.0;
                vo.legacy_phase += vo.legacy_inc;
                if (vo.legacy_phase >= 1.0) vo.legacy_phase -= 1.0;
            },
            .poly => for (c.buf) |*o| {
                o.* = vo.osc.next();
            },
            .none => {},
            .trap_f32_phase => for (c.buf) |*o| {
                o.* = 2.0 * @as(f64, @floatCast(vo.trap_phase_f32)) - 1.0;
                vo.trap_phase_f32 += vo.trap_inc_f32;
                if (vo.trap_phase_f32 >= 1.0) vo.trap_phase_f32 -= 1.0;
            },
        }
        switch (fm) {
            .none => {},
            .filter => {
                vo.filter.prepareBlock(@intCast(c.buf.len));
                for (c.buf) |*o| o.* = vo.filter.process(o.*);
            },
            .trap_tan_per_sample => for (c.buf) |*o| {
                o.* = trapTanPerSample(vo, o.*);
            },
        }
        for (c.buf) |x| acc += x;
    }
    c.checksum += acc;
    const v: u64 = @intFromFloat(@abs(acc));
    return v;
}

/// TRAMPA (no es la implementación del módulo): `tan()` por muestra.
fn trapTanPerSample(vo: *Voice, x: f64) f64 {
    // TRAMPA: `tan()` recalculado en cada muestra a partir del cutoff en Hz.
    // El cutoff se lee del estado del filtro (campo mutable) para que el
    // optimizador no pueda evacuar el `tan()` fuera del bucle.
    const g = @tan(std.math.pi * vo.filter.cutoff_hz / vo.filter.sample_rate);
    const k = 1.0 / vo.filter.q_value;
    const a1 = 1.0 / (1.0 + g * (g + k));
    const a2 = g * a1;
    const a3 = g * a2;
    const v3 = x - vo.filter.ic2eq;
    const v1 = a1 * vo.filter.ic1eq + a2 * v3;
    const v2 = vo.filter.ic2eq + a2 * vo.filter.ic1eq + a3 * v3;
    vo.filter.ic1eq = 2.0 * v1 - vo.filter.ic1eq;
    vo.filter.ic2eq = 2.0 * v2 - vo.filter.ic2eq;
    return v2;
}

const Stats = struct { p50: u64, p99: u64, min: u64, max: u64 };

fn pct(samples: []const u64, p: f64) u64 {
    const idx = p * @as(f64, @floatFromInt(samples.len - 1));
    const lo: usize = @intFromFloat(@floor(idx));
    return samples[lo];
}

/// Mide p50/p99 por quantum. O(K) por iteración.
fn measure(io: std.Io, c: *Ctx, comptime op: fn (*Ctx) u64, samples: []u64) Stats {
    for (0..5) |_| std.mem.doNotOptimizeAway(op(c));
    for (samples) |*s| {
        const t0 = std.Io.Timestamp.now(io, .boot);
        const r = op(c);
        const t1 = std.Io.Timestamp.now(io, .boot);
        std.mem.doNotOptimizeAway(r);
        s.* = @intCast(t0.durationTo(t1).nanoseconds);
    }
    std.mem.sort(u64, samples, {}, std.sort.asc(u64));
    return .{ .p50 = pct(samples, 0.5), .p99 = pct(samples, 0.99), .min = samples[0], .max = samples[samples.len - 1] };
}

const Op = enum { legacy, poly, poly_filt, legacy_filt, trap_tan, trap_f32, mixer_only, filter_only, filter_only_sample };

const Scenario = struct {
    name: []const u8,
    shape: polyblep.Shape,
    smoothing: svfmod.Smoothing,
    freq: f32,
    cutoff: f32,
    q: f32,
    op: Op,
};

fn sLegacy(c: *Ctx) u64 {
    return renderQuantum(c, .legacy, .none);
}
fn sPolySaw(c: *Ctx) u64 {
    return renderQuantum(c, .poly, .none);
}
fn sPolySawFilt(c: *Ctx) u64 {
    return renderQuantum(c, .poly, .filter);
}
fn sLegacyFilt(c: *Ctx) u64 {
    return renderQuantum(c, .legacy, .filter);
}
fn sTrapTan(c: *Ctx) u64 {
    return renderQuantum(c, .poly, .trap_tan_per_sample);
}
fn sTrapF32(c: *Ctx) u64 {
    return renderQuantum(c, .trap_f32_phase, .none);
}
fn sMixerOnly(c: *Ctx) u64 {
    return renderQuantum(c, .none, .none);
}
fn sFilterOnly(c: *Ctx) u64 {
    return renderQuantum(c, .none, .filter);
}
fn sFilterOnlySample(c: *Ctx) u64 {
    return renderQuantum(c, .none, .filter);
}

fn makeCtx(alloc: std.mem.Allocator, sc: Scenario) !Ctx {
    const voices = try alloc.alloc(Voice, n_voices);
    for (voices, 0..) |*vo, i| {
        const detune: f32 = 1.0 + 0.002 * @as(f32, @floatFromInt(i % 7));
        const f = sc.freq * detune;
        vo.* = .{
            .osc = polyblep.Osc.init(sr, f, sc.shape),
            .filter = svfmod.Svf.init(sr, .lowpass, sc.smoothing),
            .legacy_phase = 0.0,
            .legacy_inc = @as(f64, f) / @as(f64, sr),
            .trap_phase_f32 = 0.0,
            .trap_inc_f32 = f / sr,
        };
        vo.filter.setCutoff(sc.cutoff, sc.q);
        vo.osc.noteOn(0.0);
    }
    const buf = try alloc.alloc(f64, quantum);
    return .{ .voices = voices, .buf = buf };
}

fn benchDenorm(io: std.Io, alloc: std.mem.Allocator, n: usize) !void {
    const samples = try alloc.alloc(u64, n);
    var buf: [quantum]f64 = undefined;
    // (a) estado denormal persistente: la cola de un filtro resonante cae aquí
    //     y se queda ahí; con FTZ/DAZ el hardware lo vacía a cero.
    for ([_]bool{ false, true }) |ftz| {
        var s = svfmod.Svf.init(sr, .lowpass, .block);
        s.setCutoff(20.0, 30.0);
        s.ic1eq = 1.0e-320;
        s.ic2eq = 1.0e-320;
        setFtzDx(ftz);
        for (0..5) |_| {
            s.prepareBlock(quantum);
            for (&buf) |*o| o.* = s.process(0.0);
        }
        for (samples) |*sm| {
            const t0 = std.Io.Timestamp.now(io, .boot);
            s.prepareBlock(quantum);
            for (&buf) |*o| o.* = s.process(0.0);
            const t1 = std.Io.Timestamp.now(io, .boot);
            sm.* = @intCast(t0.durationTo(t1).nanoseconds);
        }
        std.mem.sort(u64, samples, {}, std.sort.asc(u64));
        std.debug.print("DENORM_STATE\tftz={any}\tp50={d}\tp99={d}\n", .{ ftz, pct(samples, 0.5), pct(samples, 0.99) });
    }
    // (b) entrada denormal en cada muestra: coste por muestra con y sin FTZ
    for ([_]bool{ false, true }) |ftz| {
        var s = svfmod.Svf.init(sr, .lowpass, .block);
        s.setCutoff(20.0, 30.0);
        setFtzDx(ftz);
        for (0..5) |_| {
            s.prepareBlock(quantum);
            for (&buf) |*o| o.* = s.process(1.0e-320);
        }
        for (samples) |*sm| {
            const t0 = std.Io.Timestamp.now(io, .boot);
            s.prepareBlock(quantum);
            for (&buf) |*o| o.* = s.process(1.0e-320);
            const t1 = std.Io.Timestamp.now(io, .boot);
            sm.* = @intCast(t0.durationTo(t1).nanoseconds);
        }
        std.mem.sort(u64, samples, {}, std.sort.asc(u64));
        std.debug.print("DENORM_INPUT\tftz={any}\tp50={d}\tp99={d}\tdenormal_presente={s}\n", .{
            ftz,
            pct(samples, 0.5),
            pct(samples, 0.99),
            if (s.ic1eq != 0.0) "si" else "no (flush a 0)",
        });
    }
    setFtzDx(true);
}


// ===== H1: la ruta del motor (fuente -> FFT/OLA -> sink PCM) =====

const H1_N: usize = 512; // tamaño de la FFT
const H1_H: usize = 128; // hop = quantum
const h1_deadline_ns: u64 = 2_667_000; // 2.67 ms: quantum de 128 frames a 48 kHz

/// Mide el coste por quantum de la ruta H1 y el de la FFT aislada por tamaño.
/// O(K) por iteracion de medicion.
fn benchH1(io: std.Io, alloc: std.mem.Allocator, counter: *CountAlloc) !void {
    var eng = engine_mod.Engine(H1_N, H1_H).init(.{ .sample_rate = sr, .freq = 440.0, .amp = 0.5 });
    var out: [H1_H]f32 = undefined;
    const samples = try alloc.alloc(u64, iters);

    for (0..5) |_| {
        eng.render(&out);
        std.mem.doNotOptimizeAway(out);
    }
    const before = counter.allocs;
    var xruns: u64 = 0;
    for (samples) |*sm| {
        const t0 = std.Io.Timestamp.now(io, .boot);
        eng.render(&out);
        const t1 = std.Io.Timestamp.now(io, .boot);
        const ns: u64 = @intCast(t0.durationTo(t1).nanoseconds);
        std.mem.doNotOptimizeAway(out);
        sm.* = ns;
        if (ns > h1_deadline_ns) xruns += 1;
    }
    const allocs = counter.allocs - before;
    std.mem.sort(u64, samples, {}, std.sort.asc(u64));
    const p50 = pct(samples, 0.5);
    const p99 = pct(samples, 0.99);
    std.debug.print("SCEN\th1_engine_quantum\tp50={d}ns\tp99={d}ns\tmin={d}\tmax={d}\tallocs={d}\txruns={d}\tfft_size={d}\thop={d}\n", .{
        p50, p99, samples[0], samples[samples.len - 1], allocs, xruns, H1_N, H1_H,
    });
    std.debug.print("H1_BUDGET\tp50_pct_del_quantum={d:.4}\tp99_pct_del_quantum={d:.4}\tp50_ms={d:.4}\tdeadline_ms={d:.3}\n", .{
        100.0 * @as(f64, @floatFromInt(p50)) / @as(f64, @floatFromInt(h1_deadline_ns)),
        100.0 * @as(f64, @floatFromInt(p99)) / @as(f64, @floatFromInt(h1_deadline_ns)),
        @as(f64, @floatFromInt(p50)) / 1e6,
        @as(f64, @floatFromInt(h1_deadline_ns)) / 1e6,
    });

    // Coste de la FFT aislada por tamaño, y su coste por segundo a 48 kHz.
    inline for (.{ 256, 512, 1024, 2048, 4096 }) |n| {
        const F = fft_mod.Fft(n);
        var re: [n]f64 = undefined;
        var im: [n]f64 = undefined;
        for (0..n) |i| {
            re[i] = @sin(@as(f64, @floatFromInt(i)) * 0.01);
            im[i] = 0;
        }
        for (0..5) |_| F.forward(&re, &im);
        var fs: [64]u64 = undefined;
        for (&fs) |*sm| {
            const t0 = std.Io.Timestamp.now(io, .boot);
            F.forward(&re, &im);
            const t1 = std.Io.Timestamp.now(io, .boot);
            std.mem.doNotOptimizeAway(re);
            sm.* = @intCast(t0.durationTo(t1).nanoseconds);
        }
        std.mem.sort(u64, &fs, {}, std.sort.asc(u64));
        const med = fs[32];
        const hop = n / 4;
        const por_segundo = @as(f64, @floatFromInt(med)) * (@as(f64, sr) / @as(f64, @floatFromInt(hop)));
        std.debug.print("FFT\tN={d}\tp50={d}ns\tfft_por_segundo={d:.1}\tcpu_pct_de_un_core={d:.5}\n", .{
            n, med, @as(f64, sr) / @as(f64, @floatFromInt(hop)), 100.0 * por_segundo / 1e9,
        });
    }
}


// ===== H2: runtime del grafo (SPSC + automatizacion sample-accurate) =====

fn benchH2(io: std.Io, alloc: std.mem.Allocator, counter: *CountAlloc) !void {
    var rt = runtime_mod.Runtime.init();
    try rt.buildDefault(sr);
    var out: [runtime_mod.quantum]f32 = undefined;
    const samples = try alloc.alloc(u64, iters);

    for (0..5) |_| {
        rt.render(&out);
        std.mem.doNotOptimizeAway(out);
    }
    const before = counter.allocs;
    var xruns: u64 = 0;
    for (samples) |*sm| {
        const t0 = std.Io.Timestamp.now(io, .boot);
        rt.render(&out);
        const t1 = std.Io.Timestamp.now(io, .boot);
        const ns: u64 = @intCast(t0.durationTo(t1).nanoseconds);
        std.mem.doNotOptimizeAway(out);
        sm.* = ns;
        if (ns > h1_deadline_ns) xruns += 1;
    }
    const allocs = counter.allocs - before;
    std.mem.sort(u64, samples, {}, std.sort.asc(u64));
    const p50 = pct(samples, 0.5);
    const p99 = pct(samples, 0.99);
    std.debug.print("SCEN\th2_runtime_quantum\tp50={d}ns\tp99={d}ns\tmin={d}\tmax={d}\tallocs={d}\txruns={d}\tnodes=3\n", .{
        p50, p99, samples[0], samples[samples.len - 1], allocs, xruns,
    });
    std.debug.print("H2_BUDGET\tp50_pct_del_quantum={d:.4}\tp99_pct_del_quantum={d:.4}\tp50_ms={d:.4}\n", .{
        100.0 * @as(f64, @floatFromInt(p50)) / @as(f64, @floatFromInt(h1_deadline_ns)),
        100.0 * @as(f64, @floatFromInt(p99)) / @as(f64, @floatFromInt(h1_deadline_ns)),
        @as(f64, @floatFromInt(p50)) / 1e6,
    });

    // coste por comando del SPSC (push + pop por comando)
    {
        var ring = spsc_mod.Spsc(1024).init();
        var cmd: spsc_mod.Command = .{};
        var fs: [64]u64 = undefined;
        for (&fs) |*sm| {
            const t0 = std.Io.Timestamp.now(io, .boot);
            for (0..1000) |_| {
                _ = ring.push(.{ .value = 1.0 });
                _ = ring.pop(&cmd);
            }
            const t1 = std.Io.Timestamp.now(io, .boot);
            sm.* = @intCast(@divTrunc(t0.durationTo(t1).nanoseconds, 1000));
        }
        std.mem.sort(u64, &fs, {}, std.sort.asc(u64));
        std.debug.print("SPSC\tpor_comando_p50={d}ns\tp99={d}ns\n", .{ fs[32], fs[63] });
    }
}

pub fn main(init: std.process.Init) !void {
    const io = init.io;
    const alloc = init.arena.allocator();
    var counter = CountAlloc{ .base = init.gpa };
    const a = counter.allocator();

    std.debug.print("PLATFORM\tarch={s}\tos={s}\tcpus={d}\nsr={d}\tquantum={d}\tvoices={d}\titers={d}\n", .{
        @tagName(@import("builtin").cpu.arch),
        @tagName(@import("builtin").os.tag),
        std.Thread.getCpuCount() catch 0,
        sr,
        quantum,
        n_voices,
        iters,
    });

    setFtzDx(true);

    const scenarios = [_]Scenario{
        .{ .name = "legacy_saw_1mul", .shape = .saw, .smoothing = .block, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .legacy },
        .{ .name = "polyblep_saw_1edge", .shape = .saw, .smoothing = .block, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .poly },
        .{ .name = "polyblep_square_2edge", .shape = .square, .smoothing = .block, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .poly },
        .{ .name = "polyblep_tri_2edge", .shape = .triangle, .smoothing = .block, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .poly },
        .{ .name = "mixer_only_64voices", .shape = .saw, .smoothing = .block, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .mixer_only },
        .{ .name = "filter_only_svf_block", .shape = .saw, .smoothing = .block, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .filter_only },
        .{ .name = "filter_only_svf_persample", .shape = .saw, .smoothing = .per_sample, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .filter_only_sample },
        .{ .name = "legacy_saw_plus_svf_block", .shape = .saw, .smoothing = .block, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .legacy_filt },
        .{ .name = "polyblep_saw_plus_svf_block", .shape = .saw, .smoothing = .block, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .poly_filt },
        .{ .name = "polyblep_saw_plus_svf_persample", .shape = .saw, .smoothing = .per_sample, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .poly_filt },
        .{ .name = "trap_tan_per_sample", .shape = .saw, .smoothing = .per_sample, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .trap_tan },
        .{ .name = "trap_f32_phase", .shape = .saw, .smoothing = .block, .freq = 440.0, .cutoff = 1000.0, .q = 0.707, .op = .trap_f32 },
    };

    const samples = try alloc.alloc(u64, iters);
    for (scenarios) |sc| {
        var c = try makeCtx(a, sc);
        const before = counter.allocs;
        const st = switch (sc.op) {
            .legacy => measure(io, &c, sLegacy, samples),
            .poly => measure(io, &c, sPolySaw, samples),
            .poly_filt => measure(io, &c, sPolySawFilt, samples),
            .legacy_filt => measure(io, &c, sLegacyFilt, samples),
            .trap_tan => measure(io, &c, sTrapTan, samples),
            .trap_f32 => measure(io, &c, sTrapF32, samples),
            .mixer_only => measure(io, &c, sMixerOnly, samples),
            .filter_only => measure(io, &c, sFilterOnly, samples),
            .filter_only_sample => measure(io, &c, sFilterOnlySample, samples),
        };
        const allocs = counter.allocs - before;
        const pvs: f64 = @as(f64, @floatFromInt(st.p50)) / @as(f64, @floatFromInt(n_voices * quantum));
        const pvs99: f64 = @as(f64, @floatFromInt(st.p99)) / @as(f64, @floatFromInt(n_voices * quantum));
        std.debug.print("SCEN\t{s}\tp50={d}ns\tp99={d}ns\tmin={d}\tmax={d}\tns_voice_sample_p50={d:.3}\tns_voice_sample_p99={d:.3}\tallocs={d}\n", .{
            sc.name, st.p50, st.p99, st.min, st.max, pvs, pvs99, allocs,
        });
    }

    try benchDenorm(io, alloc, 4096);
    try benchH1(io, alloc, &counter);
    try benchH2(io, alloc, &counter);
}
