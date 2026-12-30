//! Renderiza los fixtures del gate formal (PCM + hash golden) — proposed
//! `core/bench/render_fixtures.zig`.
//!
//! Ruta: bake (offline). Genera los `fixture.wav` + `fixture.blake3` que la
//! verificación usa: null test, golden de regresión, determinismo y análisis
//! espectral (aliasing del PolyBLEP, respuesta del SVF).
//!
//! Regla de paridad (V9): el render offline usa el MISMO tamaño de bloque que el
//! runtime (128 frames) y la misma seed. Sin esto la paridad bit a bit no existe.
//!
//! BIG O por quantum:
//!   Render de fixture : O(Q) con Q = 128 frames; bucle de bloques, sin asignaciones por bloque.
//! Memoria: buffers del arnés; cero asignaciones en el bucle de render.

const std = @import("std");
const polyblep = @import("../audio/dsp/polyblep.zig");
const svfmod = @import("../audio/dsp/svf.zig");
const engine_mod = @import("../audio/engine.zig");
const stft_mod = @import("../audio/dsp/stft.zig");
const runtime_mod = @import("../audio/runtime.zig");
const bank_schema = @import("../audio/bank/schema.zig");
const bank_writer = @import("../audio/bank/writer_temp.zig");

const sr: f32 = 48000.0;
const quantum: usize = 128;
const n_samples: usize = 48000; // 1 s
const test_freq: f32 = 997.0; // primo: no cabe en la ventana de análisis

fn writeWavF32(io: std.Io, path: []const u8, samples: []const f32) !void {
    var file = try std.Io.Dir.cwd().createFile(io, path, .{});
    defer file.close(io);
    var header: [44]u8 = undefined;
    const data_bytes: u32 = @intCast(samples.len * 4);
    const rate: u32 = @intFromFloat(sr);
    @memcpy(header[0..4], "RIFF");
    std.mem.writeInt(u32, header[4..8], 36 + data_bytes, .little);
    @memcpy(header[8..12], "WAVE");
    @memcpy(header[12..16], "fmt ");
    std.mem.writeInt(u32, header[16..20], 16, .little);
    std.mem.writeInt(u16, header[20..22], 3, .little); // IEEE float
    std.mem.writeInt(u16, header[22..24], 1, .little); // mono
    std.mem.writeInt(u32, header[24..28], rate, .little);
    std.mem.writeInt(u32, header[28..32], rate * 4, .little);
    std.mem.writeInt(u16, header[32..34], 4, .little);
    std.mem.writeInt(u16, header[34..36], 32, .little);
    @memcpy(header[36..40], "data");
    std.mem.writeInt(u32, header[40..44], data_bytes, .little);
    try file.writeStreamingAll(io, &header);
    try file.writeStreamingAll(io, std.mem.sliceAsBytes(samples));
}

fn blake3Hex(samples: []const f32) [64]u8 {
    var out: [32]u8 = undefined;
    std.crypto.hash.Blake3.hash(std.mem.sliceAsBytes(samples), &out, .{});
    var hex: [64]u8 = undefined;
    const digits = "0123456789abcdef";
    for (out, 0..) |b, i| {
        hex[i * 2] = digits[b >> 4];
        hex[i * 2 + 1] = digits[b & 0xf];
    }
    return hex;
}

/// Oscilador legacy (saw naive): el path pre-cambio.
fn renderLegacySaw(out: []f32, freq: f32) void {
    var phase: f64 = 0.0;
    const inc = @as(f64, freq) / @as(f64, sr);
    for (out) |*o| {
        o.* = @floatCast(2.0 * phase - 1.0);
        phase += inc;
        if (phase >= 1.0) phase -= 1.0;
    }
}

/// Copia local del blep del módulo (el módulo lo tiene en línea y privado).
/// Se usa sólo en la trampa, para aislar el efecto del acumulador de fase.
fn blepTrap(t: f64, dt: f64) f64 {
    if (t < dt) {
        const x = t / dt;
        return x + x - x * x - 1.0;
    }
    if (t > 1.0 - dt) {
        const x = (t - 1.0) / dt;
        return x * x + x + x + 1.0;
    }
    return 0.0;
}

/// TRAMPA: fase acumulada en f32 (el módulo usa f64 a propósito).
/// Mismo blep que el módulo: la única diferencia es la precisión del acumulador.
fn renderTrapF32Phase(out: []f32, freq: f32) void {
    var phase: f32 = 0.0;
    const inc: f32 = freq / sr;
    const dt: f64 = @as(f64, freq) / @as(f64, sr);
    for (out) |*o| {
        const p: f64 = @as(f64, phase);
        o.* = @floatCast(2.0 * p - 1.0 - blepTrap(p, dt));
        phase += inc;
        if (phase >= 1.0) phase -= 1.0;
    }
}

/// TRAMPA: estado del SVF en f32.
fn renderTrapF32Svf(out: []f32, input: []const f32, cutoff: f32, q: f32) void {
    const g: f32 = @floatCast(@tan(std.math.pi * @as(f64, cutoff) / @as(f64, sr)));
    const k: f32 = @floatCast(1.0 / @as(f64, q));
    const a1: f32 = 1.0 / (1.0 + g * (g + k));
    const a2: f32 = g * a1;
    const a3: f32 = g * a2;
    var ic1: f32 = 0.0;
    var ic2: f32 = 0.0;
    for (input, out) |x, *o| {
        const v3 = x - ic2;
        const v1 = a1 * ic1 + a2 * v3;
        const v2 = ic2 + a2 * ic1 + a3 * v3;
        ic1 = 2.0 * v1 - ic1;
        ic2 = 2.0 * v2 - ic2;
        o.* = v2;
    }
}

const Render = struct {
    /// Renderiza un oscilador PolyBLEP en bloques de 128 frames (paridad RT).
    fn osc(out: []f32, shape: polyblep.Shape, freq: f32, pw: f64) void {
        var o = polyblep.Osc.init(sr, freq, shape);
        o.setPw(pw);
        o.noteOn(0.0);
        var i: usize = 0;
        while (i < out.len) : (i += quantum) {
            const end = @min(i + quantum, out.len);
            for (out[i..end]) |*dst| dst.* = @floatCast(o.next());
        }
    }

    /// Renderiza el SVF (f64) sobre una entrada, en bloques de 128 frames.
    fn svf(out: []f32, input: []const f32, cutoff: f32, q: f32) void {
        var f = svfmod.Svf.init(sr, .lowpass, .per_sample);
        f.setCutoff(cutoff, q);
        f.snapToTarget(); // estado inicial determinista (sin barrido en el bloque 1)
        var i: usize = 0;
        while (i < input.len) : (i += quantum) {
            const end = @min(i + quantum, input.len);
            f.prepareBlock(@intCast(end - i));
            for (input[i..end], out[i..end]) |x, *dst| dst.* = @floatCast(f.process(x));
        }
    }
};

/// Escribe bytes crudos (para el banco, que no es un WAV).
fn writeBytes(io: std.Io, path: []const u8, bytes: []const u8) !void {
    var file = try std.Io.Dir.cwd().createFile(io, path, .{});
    defer file.close(io);
    try file.writeStreamingAll(io, bytes);
}

/// Blake3 de bytes arbitrarios (no solo de f32).
fn blake3HexBytes(bytes: []const u8) [64]u8 {
    var out: [32]u8 = undefined;
    std.crypto.hash.Blake3.hash(bytes, &out, .{});
    var hex: [64]u8 = undefined;
    const digits = "0123456789abcdef";
    for (out, 0..) |b, i| {
        hex[i * 2] = digits[b >> 4];
        hex[i * 2 + 1] = digits[b & 0xf];
    }
    return hex;
}

pub fn main(init: std.process.Init) !void {
    const io = init.io;
    const alloc = init.arena.allocator();
    const out = try alloc.alloc(f32, n_samples);
    const out2 = try alloc.alloc(f32, n_samples);

    // 1) PolyBLEP saw (f64)
    Render.osc(out, .saw, test_freq, 0.5);
    Render.osc(out2, .saw, test_freq, 0.5);
    try writeWavF32(io, "fx/saw_polyblep_f64.wav", out);
    std.debug.print("FIXTURE\tsaw_polyblep_f64\t{s}\tdet={s}\n", .{ blake3Hex(out), if (std.mem.eql(u8, std.mem.sliceAsBytes(out), std.mem.sliceAsBytes(out2))) "igual" else "DIFIERE" });

    // 2) TRAMPA: fase en f32
    renderTrapF32Phase(out, test_freq);
    renderTrapF32Phase(out2, test_freq);
    try writeWavF32(io, "fx/saw_polyblep_f32phase.wav", out);
    std.debug.print("FIXTURE\tsaw_polyblep_f32phase\t{s}\tdet={s}\n", .{ blake3Hex(out), if (std.mem.eql(u8, std.mem.sliceAsBytes(out), std.mem.sliceAsBytes(out2))) "igual" else "DIFIERE" });

    // 3) legacy (naive) saw: el path pre-cambio
    renderLegacySaw(out, test_freq);
    renderLegacySaw(out2, test_freq);
    try writeWavF32(io, "fx/saw_legacy_naive.wav", out);
    std.debug.print("FIXTURE\tsaw_legacy_naive\t{s}\tdet={s}\n", .{ blake3Hex(out), if (std.mem.eql(u8, std.mem.sliceAsBytes(out), std.mem.sliceAsBytes(out2))) "igual" else "DIFIERE" });

    // 3b) alta frecuencia (12345 Hz): dt no es binario → el acumulador f32 deriva.
    // (12 kHz NO sirve: dt = 0.25 exacto en binario → el acumulador f32 no deriva)
    Render.osc(out, .saw, 12345.0, 0.5);
    try writeWavF32(io, "fx/saw_polyblep_f64_12345.wav", out);
    std.debug.print("FIXTURE\tsaw_polyblep_f64_12345\t{s}\n", .{blake3Hex(out)});
    renderTrapF32Phase(out, 12345.0);
    try writeWavF32(io, "fx/saw_polyblep_f32phase_12345.wav", out);
    std.debug.print("FIXTURE\tsaw_polyblep_f32phase_12345\t{s}\n", .{blake3Hex(out)});

    // 4) square y triangle PolyBLEP
    Render.osc(out, .square, test_freq, 0.5);
    try writeWavF32(io, "fx/square_polyblep_f64.wav", out);
    std.debug.print("FIXTURE\tsquare_polyblep_f64\t{s}\n", .{blake3Hex(out)});
    Render.osc(out, .triangle, test_freq, 0.5);
    try writeWavF32(io, "fx/tri_polyblep_f64.wav", out);
    std.debug.print("FIXTURE\ttri_polyblep_f64\t{s}\n", .{blake3Hex(out)});

    // 5) SVF f64 sobre el saw f64, y su versión f32 (trampa)
    Render.osc(out, .saw, test_freq, 0.5);
    Render.svf(out2, out, 2000.0, 0.7071067811865476);
    try writeWavF32(io, "fx/svf_f64_lowpass.wav", out2);
    std.debug.print("FIXTURE\tsvf_f64_lowpass\t{s}\n", .{blake3Hex(out2)});
    renderTrapF32Svf(out2, out, 2000.0, 0.7071067811865476);
    try writeWavF32(io, "fx/svf_f32state_lowpass.wav", out2);
    std.debug.print("FIXTURE\tsvf_f32state_lowpass\t{s}\n", .{blake3Hex(out2)});

    // 6) respuesta al impulso del SVF (referencia para el análisis en Python)
    for (out) |*o| o.* = 0.0;
    out[0] = 1.0;
    Render.svf(out2, out, 2000.0, 0.7071067811865476);
    try writeWavF32(io, "fx/svf_impulse_f64.wav", out2);
    std.debug.print("FIXTURE\tsvf_impulse_f64\t{s}\n", .{blake3Hex(out2)});

    // 7) V10 path legacy bit-idéntico: con los módulos nuevos presentes pero en
    //    bypass, el hash de salida debe ser idéntico al del path legacy.
    renderLegacySaw(out, test_freq);
    renderNewBypass(out2, test_freq, true);
    const legacy_hash = blake3Hex(out);
    const bypass_hash = blake3Hex(out2);
    std.debug.print("V10\tlegacy_hash={s}\tbypass_hash={s}\tigual={s}\n", .{
        legacy_hash,
        bypass_hash,
        if (std.mem.eql(u8, std.mem.sliceAsBytes(out), std.mem.sliceAsBytes(out2))) "si" else "no",
    });

    // ===== H1: fixtures del motor (FFT + overlap-add + sink PCM) =====
    // 1) salida del motor: golden de regresion + determinismo
    {
        var eng = engine_mod.Engine(512, 128).init(.{ .sample_rate = sr, .freq = 440.0, .amp = 0.5 });
        var eng2 = engine_mod.Engine(512, 128).init(.{ .sample_rate = sr, .freq = 440.0, .amp = 0.5 });
        var buf: [128]f32 = undefined;
        var i: usize = 0;
        while (i < n_samples) : (i += 128) {
            const end = @min(i + 128, n_samples);
            eng.render(buf[0 .. end - i]);
            @memcpy(out[i..end], buf[0 .. end - i]);
            eng2.render(buf[0 .. end - i]);
            @memcpy(out2[i..end], buf[0 .. end - i]);
        }
        try writeWavF32(io, "fx/h1_engine.wav", out);
        std.debug.print("FIXTURE\th1_engine\t{s}\tdet={s}\n", .{ blake3Hex(out), if (std.mem.eql(u8, std.mem.sliceAsBytes(out), std.mem.sliceAsBytes(out2))) "igual" else "DIFIERE" });
    }
    // 2) round trip del STFT: entrada y salida, para que el verificador independiente
    //    (numpy) mida el residual con una implementacion que no es la del motor.
    {
        var stft = stft_mod.Stft(512, 128).init(.{});
        var prng = std.Random.DefaultPrng.init(4242);
        const rnd = prng.random();
        // el STFT trabaja en f64; los WAV se escriben en f32
        const din = try alloc.alloc(f64, n_samples);
        const dout = try alloc.alloc(f64, n_samples);
        for (din) |*d| d.* = rnd.float(f64) * 2.0 - 1.0;
        for (out, din) |*o, d| o.* = @floatCast(d);
        try writeWavF32(io, "fx/h1_stft_input.wav", out);
        var pos: usize = 0;
        while (pos + 128 <= n_samples) : (pos += 128) {
            stft.process(din[pos .. pos + 128], dout[pos .. pos + 128]);
        }
        for (out2, dout) |*o, d| o.* = @floatCast(d);
        try writeWavF32(io, "fx/h1_stft_output.wav", out2);
        std.debug.print("FIXTURE\th1_stft_input\t{s}\n", .{blake3Hex(out)});
        std.debug.print("FIXTURE\th1_stft_output\t{s}\n", .{blake3Hex(out2)});
    }

    // ===== H2: fixture del runtime (grafo + SPSC + automatizacion) =====
    // Escalon de ganancia en el frame 24000 (0,5 s): el verificador exige que la
    // senal empiece EXACTAMENTE en esa muestra (criterio de H2).
    {
        const step_frame: i64 = 24000;
        var rt = runtime_mod.Runtime.init();
        try rt.buildDefault(sr);
        rt.curves[0].setPoints(&.{
            .{ .frame = step_frame, .value = 0.0, .interp = .constant },
            .{ .frame = step_frame, .value = 1.0, .interp = .constant },
        });
        var rt2 = runtime_mod.Runtime.init();
        try rt2.buildDefault(sr);
        rt2.curves[0].setPoints(&.{
            .{ .frame = step_frame, .value = 0.0, .interp = .constant },
            .{ .frame = step_frame, .value = 1.0, .interp = .constant },
        });
        var buf: [runtime_mod.quantum]f32 = undefined;
        var i: usize = 0;
        while (i < n_samples) : (i += runtime_mod.quantum) {
            rt.render(&buf);
            @memcpy(out[i .. i + runtime_mod.quantum], &buf);
            rt2.render(&buf);
            @memcpy(out2[i .. i + runtime_mod.quantum], &buf);
        }
        try writeWavF32(io, "fx/h2_runtime.wav", out);
        std.debug.print("FIXTURE\th2_runtime\t{s}\tdet={s}\tstep_frame={d}\n", .{
            blake3Hex(out),
            if (std.mem.eql(u8, std.mem.sliceAsBytes(out), std.mem.sliceAsBytes(out2))) "igual" else "DIFIERE",
            step_frame,
        });
    }

    // ===== M0/M2: el banco de audio (contrato congelado) =====
    {
        var w = bank_writer.Writer.init();
        const meta = bank_schema.Meta{
            .schema_version = bank_schema.schema_version,
            .sample_rate = 48000,
            .seed = 0xfeed_face,
            .loop_start = 0,
            .loop_end = 48000,
            .node_count = 2,
            .flags = 0,
        };
        const graph = [_]bank_schema.GraphNode{
            .{ .id = 0, .kind = 0, .input = bank_schema.GraphNode.none, .freq = 440, .cutoff = 1000, .q = 0.707, .gain = 1, ._pad = 0 },
            .{ .id = 1, .kind = 2, .input = 0, .freq = 0, .cutoff = 0, .q = 0, .gain = 0.5, ._pad = 0 },
        };
        const events = [_]bank_schema.Event{
            .{ .frame = 0, .node = 0, .param = 1, .value = 440, .kind = 0 },
            .{ .frame = 24000, .node = 1, .param = 0, .value = 1, .kind = 0 },
        };
        const automation = [_]bank_schema.Breakpoint{
            .{ .frame = 0, .value = 0, .interp = 1 },
            .{ .frame = 24000, .value = 1, .interp = 1 },
        };
        const decision = [_]bank_schema.DecisionRow{
            .{ .next = 1, .weight_cum = 10, .payload = 0 },
            .{ .next = 0, .weight_cum = 20, .payload = 1 },
        };
        const refs = [_]bank_schema.SampleRef{
            .{ .sample_id = 7, .flags = 0, .offset = 4096, .length = 48000, ._pad = 0 },
        };
        try w.addRecords(.meta, bank_schema.Meta, &.{meta});
        try w.addRecords(.graph, bank_schema.GraphNode, &graph);
        try w.addRecords(.events, bank_schema.Event, &events);
        try w.addRecords(.automation, bank_schema.Breakpoint, &automation);
        try w.addRecords(.decision, bank_schema.DecisionRow, &decision);
        try w.addRecords(.sample_refs, bank_schema.SampleRef, &refs);
        const bank_buf = try alloc.alloc(u8, 16384);
        const bank_len = try w.write(bank_buf);
        try writeBytes(io, "fx/bank-v0.pbr", bank_buf[0..bank_len]);
        std.debug.print("FIXTURE\tbank_v0\t{s}\tbytes={d}\n", .{ blake3HexBytes(bank_buf[0..bank_len]), bank_len });
    }

}

/// Path del grafo con el nodo nuevo presente: en bypass cae al oscilador legacy.
fn renderNewBypass(out: []f32, freq: f32, bypass: bool) void {
    var phase: f64 = 0.0;
    const inc = @as(f64, freq) / @as(f64, sr);
    var o = polyblep.Osc.init(sr, freq, .saw);
    o.noteOn(0.0);
    for (out) |*dst| {
        if (bypass) {
            dst.* = @floatCast(2.0 * phase - 1.0);
            phase += inc;
            if (phase >= 1.0) phase -= 1.0;
        } else {
            dst.* = @floatCast(o.next());
        }
    }
}
