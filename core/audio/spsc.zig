//! Ring SPSC lock-free de comandos: control -> audio.
//!
//! BIG O por quantum:
//!   Push            : O(1) — un solo productor (hilo de control).
//!   Pop             : O(1) — un solo consumidor (hilo de audio).
//!   Drain           : O(K) con K = comandos del bloque.
//! Memoria: buffer fijo en linea; cero asignaciones; sin locks ni syscalls.
//!
//! Invariante: exactamente UN productor y UN consumidor. Con dos productores o dos
//! consumidores el ring se corrompe: no es un problema de rendimiento, es un problema
//! de contrato.
//!
//! El registro mide 24 B, el mismo ancho que el registro Event del banco: asi el
//! comando de control y el evento del banco comparten tamano y el camino caliente los
//! recorre de la misma forma.

const std = @import("std");

pub const Command = struct {
    /// Marca del productor; -1 = sin marca. El runtime no planifica con este valor.
    /// Los comandos se consumen FIFO al inicio del quantum que drena la cola.
    frame: i64 = -1,
    node: u32 = 0,
    param: u32 = 0,
    value: f32 = 0,
    kind: Kind = .set_param,

    pub const Kind = enum(u32) {
        set_param = 0,
        note_on = 1,
        note_off = 2,
    };

    pub const size_bytes = @sizeOf(Command);
};

pub fn Spsc(comptime capacity: usize) type {
    comptime {
        if (capacity < 2 or (capacity & (capacity - 1)) != 0) @compileError("capacity debe ser potencia de dos >= 2");
    }
    const mask = capacity - 1;
    return struct {
        const Self = @This();

        buf: [capacity]Command = undefined,
        /// Productor: escribe aqui. Consumidor: lee de aqui.
        head: std.atomic.Value(u32) = std.atomic.Value(u32).init(0),
        /// Consumidor: lee aqui. Productor: mira aqui para saber si hay sitio.
        tail: std.atomic.Value(u32) = std.atomic.Value(u32).init(0),

        pub fn init() Self {
            return .{};
        }

        /// Encola un comando. O(1). Devuelve false si el ring esta lleno.
        pub fn push(self: *Self, cmd: Command) bool {
            const h = self.head.load(.monotonic);
            const t = self.tail.load(.acquire);
            if (h -% t >= capacity) return false;
            self.buf[h & mask] = cmd;
            self.head.store(h +% 1, .release);
            return true;
        }

        /// Saca un comando. O(1). Devuelve false si esta vacio.
        pub fn pop(self: *Self, out: *Command) bool {
            const t = self.tail.load(.monotonic);
            const h = self.head.load(.acquire);
            if (t == h) return false;
            out.* = self.buf[t & mask];
            self.tail.store(t +% 1, .release);
            return true;
        }

        /// Saca hasta out.len comandos. O(K).
        pub fn drain(self: *Self, out: []Command) usize {
            var n: usize = 0;
            while (n < out.len) : (n += 1) {
                if (!self.pop(out[n])) break;
            }
            return n;
        }

        /// Comandos pendientes. O(1).
        pub fn len(self: *Self) u32 {
            return self.head.load(.acquire) -% self.tail.load(.acquire);
        }
    };
}

test "el ring SPSC conserva el orden FIFO" {
    var ring = Spsc(8).init();
    var cmd: Command = .{};
    try std.testing.expect(!ring.pop(&cmd));
    for (0..4) |i| {
        try std.testing.expect(ring.push(.{ .frame = @intCast(i), .value = @floatFromInt(i) }));
    }
    try std.testing.expectEqual(@as(u32, 4), ring.len());
    for (0..4) |i| {
        try std.testing.expect(ring.pop(&cmd));
        try std.testing.expectEqual(@as(i64, @intCast(i)), cmd.frame);
    }
    try std.testing.expect(!ring.pop(&cmd));
}

test "el ring Spsc avisa cuando esta lleno" {
    var ring = Spsc(4).init();
    for (0..4) |_| try std.testing.expect(ring.push(.{}));
    try std.testing.expect(!ring.push(.{}));
    var cmd: Command = .{};
    try std.testing.expect(ring.pop(&cmd));
    try std.testing.expect(ring.push(.{}));
}

test "el ring SPSC no pierde comandos con productor y consumidor concurrentes" {
    if (@import("builtin").single_threaded) return error.SkipZigTest;
    var ring = Spsc(1024).init();
    const total: usize = 100_000;

    const Producer = struct {
        fn run(r: *Spsc(1024), n: usize) void {
            var sent: usize = 0;
            while (sent < n) {
                if (r.push(.{ .frame = @intCast(sent) })) {
                    sent += 1;
                } else {
                    std.atomic.spinLoopHint();
                }
            }
        }
    };

    const th = try std.Thread.spawn(.{}, Producer.run, .{ &ring, total });
    var got: usize = 0;
    var cmd: Command = .{};
    while (got < total) {
        if (ring.pop(&cmd)) {
            try std.testing.expectEqual(@as(i64, @intCast(got)), cmd.frame);
            got += 1;
        } else {
            std.atomic.spinLoopHint();
        }
    }
    th.join();
    try std.testing.expectEqual(total, got);
    try std.testing.expectEqual(@as(u32, 0), ring.len());
}
