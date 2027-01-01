//! Modulo `audio`: la unica puerta de entrada a core/audio.
pub const schema = @import("bank/schema.zig");
pub const reader = @import("bank/reader.zig");
pub const writer = @import("bank/writer.zig");
pub const runtime = @import("runtime.zig");
pub const graph = @import("graph.zig");
pub const spsc = @import("spsc.zig");
pub const params = @import("params.zig");
pub const engine = @import("engine.zig");
pub const fft = @import("dsp/fft.zig");
pub const stft = @import("dsp/stft.zig");
pub const svf = @import("dsp/svf.zig");
pub const window = @import("dsp/window.zig");
pub const polyblep = @import("dsp/polyblep.zig");
pub const pcm = @import("sink/pcm.zig");
pub const pull = @import("sink/pull.zig");

test {
    _ = .{ schema, reader, writer, runtime, graph, spsc, params, engine, fft, stft, svf, window, polyblep, pcm, pull };
}
