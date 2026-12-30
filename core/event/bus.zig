//! core/event/bus.zig — bus de eventos del core del TamilaEditor Lab.
//!
//! Este módulo codifica tres decisiones del proyecto:
//!
//! 1. **Payloads planos**: ningún puntero cruza el bus. Un evento son bytes fijos
//!    copiables con memcpy, el mismo modelo que usa Goose para pasar valores entre
//!    hilos ("values must be flat, with no references at any depth").
//! 2. **Handles, no punteros**: las referencias a entidades son (índice, generación).
//!    Un handle obsoleto se *detecta*; no corrompe memoria ni requiere punteros
//!    crudos entre módulos.
//! 3. **Un solo proceso, un solo productor por canal**: ring buffer SPSC, sin locks,
//!    sin ida y vuelta entre APIs y sin procesos independientes. La API del bus es
//!    la misma para el core, el editor y los módulos Goose.
//!
//! BIG O por frame:
//!   post          : O(1) — escritura en el anillo; sin locks, sin malloc.
//!   drain         : O(k), k = eventos acumulados desde el último drain.
//!   subscribe     : O(1) por suscriptor; O(s) al eliminar (compacta el vector).
//!   Handle create : O(1) por entidad (free-list).
//!   Handle destroy: O(1) — invalida por generación, no borra de un array.
//!   Memoria       : O(capacidad × sizeof(Event)) reservada al inicio; 0 mallocs en runtime.
//!
//! Invariantes:
//!   - `seq` es estrictamente monotónico y global: un hueco delata un evento perdido.
//!   - Un `Handle` con `generation` obsoleto nunca resuelve a una entidad viva.

const std = @import("std");

/// Identificador de entidad con generación. Copia de 8 bytes, plano.
pub const Handle = extern struct {
    index: u32 = invalid_index,
    generation: u32 = 0,

    pub const invalid_index = std.math.maxInt(u32);

    pub fn isNull(self: Handle) bool {
        return self.index == invalid_index;
    }
};

/// Tipos de evento. `_` es el comodín para los suscriptores.
pub const EventKind = enum(u16) {
    scene_object_created,
    scene_object_destroyed,
    transform_changed,
    timeline_playhead_changed,
    timeline_clip_changed,
    asset_imported,
    diagnostic,
    /// Evento dirigido a un módulo Goose (editor → módulo).
    module_command,
    /// Evento emitido por un módulo Goose hacia el engine (módulo → engine).
    module_event,
    /// Filtro de suscriptor: recibe cualquier tipo de evento.
    all,
    _,
};

/// Evento plano: sin punteros, tamaño fijo, copiable con memcpy.
pub const Event = extern struct {
    kind: EventKind,
    /// Módulo destinatario o emisor (0 = ninguno).
    module: u32,
    /// Entidad afectada, si la hay.
    target: Handle,
    /// Carga útil opaca pero plana (id de comando, valor, timestamp...).
    a: u64,
    b: u64,
    /// Secuencia global monotónica: los huecos delatan pérdidas.
    seq: u64,
};

/// Tabla de handles con generación y free-list.
/// O(1) por alta y por baja; el borrado no compacta nada.
pub const HandleTable = struct {
    const Slot = struct {
        generation: u32 = 1,
        alive: bool = false,
    };

    slots: []Slot,
    free: []u32,
    free_len: usize = 0,
    live: usize = 0,

    /// Crea la tabla con `capacity` slots preasignados.
    /// O(capacity) una vez, al inicio; después 0 asignaciones.
    pub fn init(allocator: std.mem.Allocator, capacity: usize) !HandleTable {
        const slots = try allocator.alloc(Slot, capacity);
        errdefer allocator.free(slots);
        const free = try allocator.alloc(u32, capacity);
        errdefer allocator.free(free);
        for (slots) |*s| s.* = .{ .generation = 1, .alive = false };
        // free-list con todos los slots, en orden inverso para que create() sea O(1).
        for (free, 0..) |*f, i| f.* = @intCast(capacity - 1 - i);
        return .{ .slots = slots, .free = free, .free_len = capacity };
    }

    pub fn deinit(self: *HandleTable, allocator: std.mem.Allocator) void {
        allocator.free(self.slots);
        allocator.free(self.free);
    }

    /// Da de alta una entidad. O(1).
    pub fn create(self: *HandleTable) ?Handle {
        if (self.free_len == 0) return null;
        self.free_len -= 1;
        const index = self.free[self.free_len];
        self.slots[index].alive = true;
        self.live += 1;
        return .{ .index = index, .generation = self.slots[index].generation };
    }

    /// Da de baja una entidad. O(1). Devuelve false si el handle ya era obsoleto.
    pub fn destroy(self: *HandleTable, h: Handle) bool {
        if (!self.isAlive(h)) return false;
        self.slots[h.index].alive = false;
        self.slots[h.index].generation +%= 1; // el handle viejo queda obsoleto
        self.free[self.free_len] = h.index;
        self.free_len += 1;
        self.live -= 1;
        return true;
    }

    /// ¿Este handle sigue apuntando a la misma entidad viva?
    /// O(1). Un handle obsoleto se detecta aquí, no se corrompe.
    pub fn isAlive(self: *const HandleTable, h: Handle) bool {
        if (h.isNull()) return false;
        if (h.index >= self.slots.len) return false;
        const s = self.slots[h.index];
        return s.alive and s.generation == h.generation;
    }
};

/// Bus de eventos SPSC: un productor, un consumidor, ring buffer de capacidad fija.
/// O(1): la capacidad se fija al compilar; el buffer se inicializa en init().
pub fn Bus(comptime capacity: usize) type {
    return struct {
        const Self = @This();
        const mask = capacity - 1;

        comptime {
            if (capacity == 0 or (capacity & (capacity - 1)) != 0)
                @compileError("Bus(capacity): la capacidad debe ser potencia de 2");
        }

        pub const Subscriber = struct {
            id: u32,
            /// Filtro por tipo; `._` recibe todo.
            kind: EventKind,
            callback: *const fn (Event, ?*anyopaque) void,
            ctx: ?*anyopaque,
            alive: bool = true,
        };

        buffer: [capacity]Event,
        /// Índice de escritura (productor).
        head: std.atomic.Value(u32),
        /// Índice de lectura (consumidor).
        tail: std.atomic.Value(u32),
        /// Secuencia global monotónica.
        seq: std.atomic.Value(u64),
        subscribers: [MaxSubscribers]Subscriber,
        subscriber_count: usize = 0,

        pub const MaxSubscribers = 64;
        pub const EventError = error{BusFull};

        /// O(1): solo atomics; el buffer queda sin inicializar (undefined).
        pub fn init() Self {
            return .{
                .buffer = undefined,
                .head = std.atomic.Value(u32).init(0),
                .tail = std.atomic.Value(u32).init(0),
                .seq = std.atomic.Value(u64).init(1),
                .subscribers = undefined,
            };
        }

        /// Publica un evento. O(1): una escritura y una.store.
        /// Devuelve error.BusFull si el consumidor no ha vaciado el anillo.
        pub fn post(self: *Self, kind: EventKind, target: Handle, module: u32, a: u64, b: u64) EventError!Event {
            const h = self.head.load(.monotonic);
            const t = self.tail.load(.acquire);
            if (h -% t >= capacity) return error.BusFull;
            const event = Event{
                .kind = kind,
                .module = module,
                .target = target,
                .a = a,
                .b = b,
                .seq = self.seq.fetchAdd(1, .monotonic),
            };
            self.buffer[h & mask] = event;
            self.head.store(h +% 1, .release);
            return event;
        }

        /// Registra un suscriptor. O(1). Devuelve su id.
        pub fn subscribe(
            self: *Self,
            kind: EventKind,
            callback: *const fn (Event, ?*anyopaque) void,
            ctx: ?*anyopaque,
        ) ?u32 {
            if (self.subscriber_count >= MaxSubscribers) return null;
            const id: u32 = @intCast(self.subscriber_count);
            self.subscribers[self.subscriber_count] = .{
                .id = id,
                .kind = kind,
                .callback = callback,
                .ctx = ctx,
            };
            self.subscriber_count += 1;
            return id;
        }

        /// Da de baja un suscriptor. O(s) en el peor caso (compacta el vector).
        pub fn unsubscribe(self: *Self, id: u32) bool {
            if (id >= self.subscriber_count) return false;
            var i = id;
            while (i + 1 < self.subscriber_count) : (i += 1) {
                self.subscribers[i] = self.subscribers[i + 1];
                self.subscribers[i].id = i;
            }
            self.subscriber_count -= 1;
            return true;
        }

        /// Vacía el bus entregando cada evento a los suscriptores que lo piden.
        /// O(k) con k = eventos acumulados.
        pub fn drain(self: *Self) void {
            var t = self.tail.load(.monotonic);
            const h = self.head.load(.acquire);
            while (t != h) {
                const event = self.buffer[t & mask];
                for (self.subscribers[0..self.subscriber_count]) |*s| {
                    if (!s.alive) continue;
                    if (s.kind != .all and s.kind != event.kind) continue;
                    s.callback(event, s.ctx);
                }
                t += 1;
                self.tail.store(t, .release);
            }
        }

        /// Nº de eventos pendientes. O(1).
        pub fn pending(self: *const Self) u32 {
            return self.head.load(.monotonic) -% self.tail.load(.monotonic);
        }
    };
}

// ── pruebas ──────────────────────────────────────────────────────────────────

const testing = std.testing;

test "post y drain conservan el orden y la secuencia" {
    var bus: Bus(8) = .init();
    const e1 = try bus.post(.diagnostic, .{}, 0, 1, 0);
    const e2 = try bus.post(.transform_changed, .{}, 0, 2, 0);
    try testing.expectEqual(@as(u64, 1), e1.seq);
    try testing.expectEqual(@as(u64, 2), e2.seq);
    try testing.expectEqual(@as(u32, 2), bus.pending());

    var seen: [2]u64 = undefined;
    var count: usize = 0;
    const Ctx = struct {
        out: *[2]u64,
        n: *usize,
        /// O(1) por evento.
        fn cb(event: Event, ctx: ?*anyopaque) void {
            const self: *@This() = @ptrCast(@alignCast(ctx.?));
            self.out[self.n.*] = event.a;
            self.n.* += 1;
        }
    };
    var ctx = Ctx{ .out = &seen, .n = &count };
    _ = bus.subscribe(.all, Ctx.cb, &ctx);
    bus.drain();
    try testing.expectEqual(@as(usize, 2), count);
    try testing.expectEqual(@as(u64, 1), seen[0]);
    try testing.expectEqual(@as(u64, 2), seen[1]);
    try testing.expectEqual(@as(u32, 0), bus.pending());
}

test "el bus lleno devuelve error.BusFull sin perder eventos" {
    var bus: Bus(4) = .init();
    for (0..4) |i| _ = try bus.post(.diagnostic, .{}, 0, i, 0);
    try testing.expectError(error.BusFull, bus.post(.diagnostic, .{}, 0, 99, 0));
    bus.drain();
    _ = try bus.post(.diagnostic, .{}, 0, 99, 0); // ya hay hueco
}

test "los suscriptores filtran por tipo y se pueden dar de baja" {
    var bus: Bus(8) = .init();
    var diag: u32 = 0;
    var all: u32 = 0;
    const D = struct {
        n: *u32,
        /// O(1) por evento.
        fn cb(_: Event, ctx: ?*anyopaque) void {
            const self: *@This() = @ptrCast(@alignCast(ctx.?));
            self.n.* += 1;
        }
    };
    var dctx = D{ .n = &diag };
    var actx = D{ .n = &all };
    const id_diag = bus.subscribe(.diagnostic, D.cb, &dctx).?;
    _ = bus.subscribe(.all, D.cb, &actx);

    _ = try bus.post(.diagnostic, .{}, 0, 0, 0);
    _ = try bus.post(.transform_changed, .{}, 0, 0, 0);
    bus.drain();
    try testing.expectEqual(@as(u32, 1), diag);
    try testing.expectEqual(@as(u32, 2), all);

    try testing.expect(bus.unsubscribe(id_diag));
    _ = try bus.post(.diagnostic, .{}, 0, 0, 0);
    bus.drain();
    try testing.expectEqual(@as(u32, 1), diag);
    try testing.expectEqual(@as(u32, 3), all);
}

test "los handles detectan obsolescencia en vez de corromper memoria" {
    var table = try HandleTable.init(testing.allocator, 4);
    defer table.deinit(testing.allocator);

    const h1 = table.create().?;
    const h2 = table.create().?;
    try testing.expect(table.isAlive(h1));
    try testing.expect(table.isAlive(h2));
    try testing.expect(!h1.isNull());

    try testing.expect(table.destroy(h1));
    try testing.expect(!table.isAlive(h1));
    try testing.expect(table.isAlive(h2)); // el otro sigue vivo

    // El slot de h1 se reutiliza, pero con otra generación.
    const h3 = table.create().?;
    try testing.expectEqual(h1.index, h3.index);
    try testing.expect(h1.generation != h3.generation);
    try testing.expect(!table.isAlive(h1)); // el handle viejo sigue siendo inválido
    try testing.expect(table.isAlive(h3));
}

test "el bus es SPSC: un hilo productor y otro consumidor" {
    var bus: Bus(256) = .init();

    const Counter = struct {
        n: u64 = 0,
        /// O(1) por evento.
        /// O(1) por evento.
        fn cb(_: Event, ctx: ?*anyopaque) void {
            const self: *@This() = @ptrCast(@alignCast(ctx.?));
            self.n += 1;
        }
    };
    var counter = Counter{};
    _ = bus.subscribe(.all, Counter.cb, &counter);

    const Producer = struct {
        b: *Bus(256),
        /// O(n) en el número de eventos publicados.
        fn run(self: *@This()) void {
            var i: u64 = 0;
            while (i < 1000) : (i += 1) {
                // Si el bus está lleno se reintenta: el contrato SPSC no bloquea
                // al productor, pero tampoco descarta eventos.
                while (true) {
                    if (self.b.post(.diagnostic, .{}, 0, i, 0)) |_| break else |_| {
                        std.Thread.yield() catch {};
                    }
                }
            }
        }
    };
    var prod = Producer{ .b = &bus };
    const thread = try std.Thread.spawn(.{}, Producer.run, .{&prod});
    defer thread.join();

    var spins: u32 = 0;
    while (counter.n < 1000 and spins < 10_000_000) : (spins += 1) {
        bus.drain();
        if (counter.n < 1000) std.Thread.yield() catch {};
    }
    try testing.expectEqual(@as(u64, 1000), counter.n);
    try testing.expectEqual(@as(u32, 0), bus.pending());
}