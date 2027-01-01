//! Bake: script Lua -> banco .pbr. Solo authoring (editor/CLI).
//!
//! Lua es control-rate: genera nodos y eventos; nunca toca el hilo de audio y el
//! runtime no lo enlaza. Cada `event{}` escribe directamente un registro del wire.
//!
//! API del script:
//!   bank{ sample_rate=48000, seed=1, loop_start=0, loop_end=0 }   -- antes de rand()
//!   id = node{ kind="source"|"filter"|"gain", input=id, freq=, cutoff=, q=, gain= }
//!   event{ frame=, node=, param="gain"|"freq"|"cutoff", value= }
//!   note_on{ frame=, node= }
//!   rand(n)  -> entero 1..n, determinista por seed
//!
//! Limites: texto (sin bytecode), sin os/io/load, memoria e instrucciones acotadas.
//! Determinismo: no iterar con pairs() sobre claves que sean tablas o funciones.
//!
//! BIG O: O(script) + O(E log E) del orden estable por frame + O(bytes) al escribir.

const std = @import("std");
const c = @import("lua");
const audio = @import("audio");
const schema = audio.schema;

pub const max_events = 1 << 16;
pub const max_bank_bytes = max_events * schema.Event.size_bytes + 4096;
const max_lua_memory = 32 << 20;
const hook_step = 1000;
const max_hooks = 50_000; // 50 M instrucciones

pub const Diagnostic = struct {
    buf: [256]u8 = undefined,
    len: usize = 0,
    pub fn message(self: *const Diagnostic) []const u8 {
        return self.buf[0..self.len];
    }
};

const Ctx = struct {
    meta: schema.Meta = .{ .schema_version = schema.schema_version, .sample_rate = 48000, .seed = 0, .loop_start = 0, .loop_end = 0, .node_count = 0, .flags = 0 },
    nodes: [audio.graph.max_nodes]schema.GraphNode = undefined,
    events: []schema.Event,
    n_events: usize = 0,
    prng: std.Random.DefaultPrng = std.Random.DefaultPrng.init(0),
    memory: usize = 0,
    hooks: usize = 0,
};

threadlocal var ctx: *Ctx = undefined;

const prelude =
    \\dofile, loadfile, load, print, collectgarbage, warn = nil, nil, nil, nil, nil, nil
    \\string.dump, math.random, math.randomseed = nil, nil, nil
    \\local set, raw, fail = setmetatable, rawget, error
    \\setmetatable = function(t, mt)
    \\  if mt and raw(mt, "__gc") ~= nil then fail("__gc no permitido", 2) end
    \\  return set(t, mt)
    \\end
;

/// Ejecuta el script y escribe el banco en `out`. El resultado ya paso el mismo
/// validador que usa el runtime.
pub fn bake(gpa: std.mem.Allocator, script: []const u8, out: []align(64) u8, diag: *Diagnostic) ![]const u8 {
    const events = try gpa.alloc(schema.Event, max_events);
    defer gpa.free(events);
    var state: Ctx = .{ .events = events };
    ctx = &state;

    const L = c.lua_newstate(alloc, &state) orelse return error.OutOfMemory;
    defer c.lua_close(L);
    inline for (.{ .{ "_G", c.luaopen_base }, .{ "math", c.luaopen_math }, .{ "string", c.luaopen_string }, .{ "table", c.luaopen_table }, .{ "coroutine", c.luaopen_coroutine } }) |lib| {
        c.luaL_requiref(L, lib[0], lib[1], 1);
        c.lua_settop(L, 0);
    }
    inline for (.{ .{ "bank", lBank }, .{ "node", lNode }, .{ "event", lEvent }, .{ "note_on", lNoteOn }, .{ "rand", lRand } }) |f| {
        c.lua_pushcclosure(L, f[1], 0);
        c.lua_setglobal(L, f[0]);
    }
    try run(L, prelude, "=prelude", diag);
    c.lua_sethook(L, hook, c.LUA_MASKCOUNT, hook_step);
    try run(L, script, "=script", diag);

    // std.sort.block es estable: eventos en el mismo frame conservan su orden.
    const used = state.events[0..state.n_events];
    std.sort.block(schema.Event, used, {}, struct {
        fn less(_: void, a: schema.Event, b: schema.Event) bool {
            return a.frame < b.frame;
        }
    }.less);
    const n = try audio.writer.write(out, .{ .meta = state.meta, .graph = state.nodes[0..state.meta.node_count], .events = used });
    _ = try audio.reader.Bank.load(out[0..n]);
    return out[0..n];
}

fn run(L: *c.lua_State, source: []const u8, name: [*:0]const u8, diag: *Diagnostic) !void {
    var status = c.luaL_loadbufferx(L, source.ptr, source.len, name, "t");
    if (status == c.LUA_OK) status = c.lua_pcallk(L, 0, 0, 0, 0, null);
    if (status == c.LUA_OK) return;
    var len: usize = 0;
    if (c.lua_type(L, -1) == c.LUA_TSTRING) {
        const msg = c.lua_tolstring(L, -1, &len);
        diag.len = @min(len, diag.buf.len);
        @memcpy(diag.buf[0..diag.len], msg[0..diag.len]);
    }
    return error.Script;
}

fn alloc(ud: ?*anyopaque, ptr: ?*anyopaque, osize: usize, nsize: usize) callconv(.c) ?*anyopaque {
    const state: *Ctx = @ptrCast(@alignCast(ud.?));
    const old = if (ptr == null) 0 else osize; // con ptr nulo, osize es el tipo
    if (nsize == 0) {
        std.c.free(ptr);
        state.memory -= old;
        return null;
    }
    if (nsize > old and state.memory - old + nsize > max_lua_memory) return null;
    const new = std.c.realloc(ptr, nsize) orelse return null;
    state.memory = state.memory - old + nsize;
    return new;
}

fn hook(L: ?*c.lua_State, _: ?*c.lua_Debug) callconv(.c) void {
    ctx.hooks += 1;
    if (ctx.hooks <= max_hooks) return;
    // Agotado: falla en cada instruccion, asi un pcall del script no lo retiene.
    c.lua_sethook(L, hook, c.LUA_MASKCOUNT, 1);
    _ = fail(L, "presupuesto de instrucciones agotado");
}

fn fail(L: ?*c.lua_State, msg: [*:0]const u8) c_int {
    _ = c.lua_pushstring(L, msg);
    return c.lua_error(L); // longjmp: ninguna funcion de aqui usa defer
}

/// Lee un campo numerico de la tabla del primer argumento.
fn number(L: ?*c.lua_State, key: [*:0]const u8, default: ?f64) f64 {
    _ = c.lua_getfield(L, 1, key);
    var ok: c_int = 0;
    const v = c.lua_tonumberx(L, -1, &ok);
    const missing = c.lua_type(L, -1) == c.LUA_TNIL;
    c.lua_settop(L, -2);
    if (ok != 0 and std.math.isFinite(v)) return v;
    if (missing) if (default) |d| return d;
    _ = c.luaL_error(L, "campo '%s' ausente o no numerico", key);
    unreachable;
}

fn integer(L: ?*c.lua_State, key: [*:0]const u8, default: ?f64, max: f64) u64 {
    const v = number(L, key, default);
    if (v < 0 or v > max or v != @floor(v)) {
        _ = c.luaL_error(L, "campo '%s' fuera de rango", key);
    }
    return @intFromFloat(v);
}

fn choice(L: ?*c.lua_State, key: [*:0]const u8, names: []const []const u8) u32 {
    _ = c.lua_getfield(L, 1, key);
    if (c.lua_type(L, -1) == c.LUA_TSTRING) {
        var len: usize = 0;
        const s = c.lua_tolstring(L, -1, &len);
        for (names, 0..) |name, i| {
            if (std.mem.eql(u8, s[0..len], name)) {
                c.lua_settop(L, -2);
                return @intCast(i);
            }
        }
    }
    _ = c.luaL_error(L, "campo '%s' no valido", key);
    unreachable;
}

const max_exact = 1 << 52;

fn lBank(L: ?*c.lua_State) callconv(.c) c_int {
    c.luaL_checktype(L, 1, c.LUA_TTABLE);
    ctx.meta.sample_rate = @intCast(integer(L, "sample_rate", 48000, 768000));
    ctx.meta.seed = integer(L, "seed", 0, max_exact);
    ctx.meta.loop_start = @intCast(integer(L, "loop_start", 0, max_exact));
    ctx.meta.loop_end = @intCast(integer(L, "loop_end", 0, max_exact));
    ctx.prng = std.Random.DefaultPrng.init(ctx.meta.seed);
    return 0;
}

fn lNode(L: ?*c.lua_State) callconv(.c) c_int {
    c.luaL_checktype(L, 1, c.LUA_TTABLE);
    const id = ctx.meta.node_count;
    if (id >= ctx.nodes.len) return fail(L, "demasiados nodos");
    const kind = choice(L, "kind", &.{ "source", "filter", "gain" });
    const input: u32 = if (kind == 0) schema.GraphNode.none else @intCast(integer(L, "input", null, @floatFromInt(id)));
    if (kind != 0 and input >= id) return fail(L, "input debe ser un nodo anterior");
    ctx.nodes[id] = .{
        .id = id,
        .kind = kind,
        .input = input,
        ._pad = 0,
        .freq = @floatCast(number(L, "freq", 440)),
        .cutoff = @floatCast(number(L, "cutoff", 1000)),
        .q = @floatCast(number(L, "q", 0.7071067811865476)),
        .gain = @floatCast(number(L, "gain", 1)),
    };
    ctx.meta.node_count += 1;
    c.lua_pushinteger(L, id);
    return 1;
}

fn push(L: ?*c.lua_State, param: u32, value: f32, kind: u32) c_int {
    const frame = integer(L, "frame", null, max_exact);
    if (ctx.meta.node_count == 0) return fail(L, "no hay nodos");
    const node = integer(L, "node", null, @floatFromInt(ctx.meta.node_count - 1));
    if (ctx.n_events >= ctx.events.len) return fail(L, "demasiados eventos");
    ctx.events[ctx.n_events] = .{ .frame = @intCast(frame), .node = @intCast(node), .param = param, .value = value, .kind = kind };
    ctx.n_events += 1;
    return 0;
}

fn lEvent(L: ?*c.lua_State) callconv(.c) c_int {
    c.luaL_checktype(L, 1, c.LUA_TTABLE);
    const param = choice(L, "param", &.{ "gain", "freq", "cutoff" });
    return push(L, param, @floatCast(number(L, "value", null)), 0);
}

fn lNoteOn(L: ?*c.lua_State) callconv(.c) c_int {
    c.luaL_checktype(L, 1, c.LUA_TTABLE);
    return push(L, 0, 0, 1);
}

fn lRand(L: ?*c.lua_State) callconv(.c) c_int {
    const n = c.luaL_checkinteger(L, 1);
    if (n < 1) return fail(L, "rand(n) exige n >= 1");
    c.lua_pushinteger(L, 1 + ctx.prng.random().intRangeLessThan(c.lua_Integer, 0, n));
    return 1;
}

// ===== pruebas =====

const testing = std.testing;

fn expectScriptError(script: []const u8, needle: []const u8) !void {
    var out: [4096]u8 align(64) = undefined;
    var diag: Diagnostic = .{};
    try testing.expectError(error.Script, bake(testing.allocator, script, &out, &diag));
    try testing.expect(std.mem.indexOf(u8, diag.message(), needle) != null);
}

const song =
    \\bank{ seed = 7 }
    \\local s = node{ kind = "source", freq = 220 }
    \\local g = node{ kind = "gain", input = s, gain = 0 }
    \\event{ frame = 300, node = g, param = "gain", value = 0 }
    \\event{ frame = 100, node = g, param = "gain", value = 1 }
    \\for i = 1, 8 do event{ frame = 1000 + i, node = s, param = "freq", value = 200 + rand(400) } end
;

test "de Lua al runtime: cada evento cae en su muestra exacta" {
    var out: [4096]u8 align(64) = undefined;
    var diag: Diagnostic = .{};
    const bank = try audio.reader.Bank.load(try bake(testing.allocator, song, &out, &diag));
    try testing.expectEqual(@as(i64, 100), bank.events[0].frame);

    var rt = audio.runtime.Runtime.init();
    try rt.loadBank(bank);
    var pcm: [3 * audio.runtime.quantum]f32 = undefined;
    var i: usize = 0;
    while (i < pcm.len) : (i += audio.runtime.quantum) rt.render(pcm[i..][0..audio.runtime.quantum]);
    for (pcm[0..100]) |v| try testing.expectEqual(@as(f32, 0), v);
    try testing.expect(pcm[100] != 0);
    try testing.expect(pcm[299] != 0);
    for (pcm[300..]) |v| try testing.expectEqual(@as(f32, 0), v);
}

test "mismo script y seed, mismos bytes; otra seed, otro banco" {
    var a: [4096]u8 align(64) = undefined;
    var b: [4096]u8 align(64) = undefined;
    var diag: Diagnostic = .{};
    const x = try bake(testing.allocator, song, &a, &diag);
    try testing.expectEqualSlices(u8, x, try bake(testing.allocator, song, &b, &diag));
    const other = try std.mem.replaceOwned(u8, testing.allocator, song, "seed = 7", "seed = 8");
    defer testing.allocator.free(other);
    try testing.expect(!std.mem.eql(u8, x, try bake(testing.allocator, other, &b, &diag)));
}

test "el sandbox no expone el sistema" {
    try expectScriptError("os.exit(1)", "os");
    try expectScriptError("io.open('x')", "io");
    try expectScriptError("load('return 1')()", "load");
    try expectScriptError("setmetatable({}, { __gc = function() end })", "__gc");
    try expectScriptError("\x1bLua", "binary");
}

test "bucles infinitos y bombas de memoria se cortan" {
    try expectScriptError("while true do end", "presupuesto");
    try expectScriptError("while true do pcall(function() while true do end end) end", "presupuesto");
    try expectScriptError("local t = {} for i = 1, 1e9 do t[i] = string.rep('x', 1e6) .. i end", "memory");
}

test "datos no validos se rechazan con mensaje" {
    try expectScriptError("node{ kind = 'gain', input = 0 }", "anterior");
    try expectScriptError("node{ kind = 'source' } event{ frame = -1, node = 0, param = 'gain', value = 1 }", "frame");
    try expectScriptError("node{ kind = 'source' } event{ frame = 0, node = 5, param = 'gain', value = 1 }", "node");
}
