// tests/all_tests.zig - Aggregates all engine unit tests
//
// Run with: zig build test

const std = @import("std");
const zigine = @import("zigine");

// Top-level test types (cannot be defined inside test functions in Zig)

const TestCounter = struct {
    n: u32 = 0,
    pub fn draw(self: *TestCounter, calls: *u32) void {
        _ = self;
        calls.* += 1;
    }
};

const TestJob = struct {
    counter: *std.atomic.Value(u32),
    pub fn run(self: *TestJob) void {
        _ = self.counter.fetchAdd(1, .seq_cst);
    }
    pub fn name(_: *TestJob) []const u8 {
        return "test";
    }
    pub fn priority(_: *TestJob) u8 {
        return 0;
    }
};

test "math: vec basics" {
    const v = zigine.math.vec;
    const a = v.vec3(3, 4, 5);
    try std.testing.expectEqual(@as(f32, 50), v.vec3_dot(a, a));
}

test "math: mat4 perspective" {
    const v = zigine.math;
    const m = v.mat4_perspective(1.0472, 1.7777, 0.1, 100.0);
    try std.testing.expect(m[0][0] > 0);
}

test "math: quat slerp" {
    const v = zigine.math;
    const a = v.quat_identity;
    const b = v.quat_from_axis_angle(v.vec3(0, 1, 0), 1.5707963);
    const half = v.quat_slerp(a, b, 0.5);
    const r = v.quat_rotate_vec3(half, v.vec3(1, 0, 0));
    try std.testing.expectApproxEqAbs(@as(f32, 0.7071), r[0], 0.001);
    try std.testing.expectApproxEqAbs(@as(f32, -0.7071), r[2], 0.001);
}

test "oop: trait dynamic dispatch" {
    const oop = zigine.core;
    const Drawable = oop.DefineTrait(struct {
        draw: *const fn (*anyopaque, *u32) void,
    });
    const CounterImpl = oop.implStruct(Drawable, TestCounter);
    var counter = TestCounter{};
    var calls: u32 = 0;
    const iface = CounterImpl.to_interface(&counter);
    iface.call("draw", .{&calls});
    try std.testing.expectEqual(@as(u32, 1), calls);
}

test "oop: RTTI instanceof" {
    const oop = zigine.core;
    const Drawable = oop.DefineTrait(struct {
        draw: *const fn (*anyopaque, *u32) void,
    });
    const CounterImpl = oop.implStruct(Drawable, TestCounter);
    var counter = TestCounter{};
    const iface = CounterImpl.to_interface(&counter);
    try std.testing.expect(iface.is(TestCounter));
}

const TestJobImpl = zigine.job.oop.implStruct(zigine.job.JobTrait, TestJob);

test "job: pool executes jobs" {
    const job_mod = zigine.job;

    var pool = try job_mod.ThreadPool.init(std.testing.allocator, 2);
    try pool.start();
    defer pool.deinit();

    var atomic_val = std.atomic.Value(u32).init(0);
    var job = TestJob{ .counter = &atomic_val };
    const iface = TestJobImpl.to_interface(&job);
    const slot = job_mod.slotFromIface(iface, null);

    var counter = job_mod.Counter.init(0);
    pool.scheduleBatch(slot, 50, &counter);
    pool.wait(&counter);

    try std.testing.expectEqual(@as(u32, 50), atomic_val.load(.seq_cst));
}

test "memory: scoped allocator tracks" {
    const mem_mod = zigine.core;
    var scoped = mem_mod.ScopedAllocator.init(std.testing.allocator);
    defer scoped.deinit();
    const a = scoped.allocator();
    const slice = try a.alloc(u32, 4);
    a.free(slice);
}

test "string: interner dedup" {
    const str_mod = zigine.core;
    var ii = str_mod.Interner.init(std.testing.allocator);
    defer ii.deinit();
    const a = try ii.intern("foo");
    const b = try ii.intern("foo");
    try std.testing.expectEqual(a, b);
}

test "frame_graph: topological sort" {
    const fg = zigine.render.frame_graph;
    var g = fg.FrameGraph.init(std.testing.allocator);
    defer g.deinit();

    const depth = try g.declareResource(.{ .name = "depth", .type = .texture, .width = 1920, .height = 1080 });
    const color = try g.declareResource(.{ .name = "color", .type = .texture, .width = 1920, .height = 1080 });
    _ = try g.addPass(.{ .name = "gbuffer", .reads = &.{}, .writes = &.{ depth, color } });
    _ = try g.addPass(.{ .name = "compose", .reads = &.{ color, depth }, .writes = &.{color} });

    const order = try g.topologicalSort(std.testing.allocator);
    defer std.testing.allocator.free(order);
    try std.testing.expectEqual(@as(usize, 2), order.len);
}

test "frame_graph: parallel buckets" {
    const fg = zigine.render.frame_graph;
    var g = fg.FrameGraph.init(std.testing.allocator);
    defer g.deinit();

    const a = try g.declareResource(.{ .name = "a", .type = .buffer, .size = 1024 });
    const b = try g.declareResource(.{ .name = "b", .type = .buffer, .size = 1024 });
    const c = try g.declareResource(.{ .name = "c", .type = .buffer, .size = 1024 });
    _ = try g.addPass(.{ .name = "compute_a", .reads = &.{}, .writes = &.{a} });
    _ = try g.addPass(.{ .name = "compute_b", .reads = &.{}, .writes = &.{b} });
    _ = try g.addPass(.{ .name = "merge", .reads = &.{ a, b }, .writes = &.{c} });

    const layers = try g.parallelBuckets(std.testing.allocator);
    defer {
        for (layers) |l| std.testing.allocator.free(l);
        std.testing.allocator.free(layers);
    }
    try std.testing.expectEqual(@as(usize, 2), layers.len);
    try std.testing.expectEqual(@as(usize, 2), layers[0].len);
}

test "scene: create + traverse" {
    const sc_mod = zigine.scene;
    var s = sc_mod.Scene.init(std.testing.allocator);
    defer s.deinit();
    const root = try s.createNode("root", null);
    _ = try s.createNode("child", root);
    try std.testing.expectEqual(@as(usize, 2), s.count());
}

test "ui: button builds draw list" {
    const editor = zigine.editor;
    var is = zigine.platform.InputState{};
    var ui = editor.UiContext.init(std.testing.allocator, &is, 800, 600);
    defer ui.deinit();
    ui.beginFrame();
    _ = try ui.button("OK");
    ui.endFrame();
    try std.testing.expect(ui.drawList().len > 0);
}

test "renderer: init + begin frame" {
    const r_mod = zigine.render;
    var r = r_mod.Renderer.init(.{});
    try std.testing.expect(r.beginFrame());
    r.endFrame();
    try std.testing.expectEqual(@as(u64, 1), r.frame_index);
}

test "camera: perspective matrix" {
    const c_mod = zigine.scene;
    var cam = c_mod.Camera{};
    cam.aspect = 16.0 / 9.0;
    const p = cam.projectionMatrix();
    try std.testing.expect(p[0][0] > 0);
    try std.testing.expect(p[1][1] < 0);
}

test "mesh: cube primitive" {
    const m_mod = zigine.scene;
    var m = try m_mod.Mesh.cube(std.testing.allocator);
    defer m.deinit();
    try std.testing.expectEqual(@as(usize, 8), m.vertices.len);
    try std.testing.expectEqual(@as(usize, 36), m.indices.len);
}

test "oop: nullable unwrap and orElse" {
    const nullable = zigine.core.Nullable;
    const n = nullable(u32).from(42);
    try std.testing.expectEqual(@as(u32, 42), n.unwrap());
    try std.testing.expectEqual(@as(u32, 42), n.unwrapOr(0));

    const empty = nullable(u32).Null;
    try std.testing.expectEqual(@as(u32, 99), empty.unwrapOr(99));

    const chained = empty.orElse(nullable(u32).from(99));
    try std.testing.expectEqual(@as(u32, 99), chained.unwrap());
}

test "oop: sealed exhaustive when()" {
    const Sealed = zigine.core.Sealed;
    const when = zigine.core.when;

    const Shape = Sealed(union(enum) {
        circle: struct { r: f32 },
        square: struct { s: f32 },
    });

    const circleArea = struct {
        fn f(c: anytype) f32 {
            return std.math.pi * c.r * c.r;
        }
    }.f;
    const squareArea = struct {
        fn f(s: anytype) f32 {
            return s.s * s.s;
        }
    }.f;

    const shape: Shape.Inner = .{ .circle = .{ .r = 1.0 } };
    const area: f32 = when(shape, .{
        .circle = circleArea,
        .square = squareArea,
    });
    try std.testing.expectApproxEqAbs(@as(f32, 3.14159), area, 0.001);
}

test "oop: extension functions" {
    const extend = zigine.core.extendFn;
    const Vec2 = @Vector(2, f32);
    const Vec2Ext = extend(Vec2, struct {
        pub fn length(v: Vec2) f32 {
            return @sqrt(v[0] * v[0] + v[1] * v[1]);
        }
    });
    const v = Vec2{ 3, 4 };
    const len = Vec2Ext.call("length", v, .{});
    try std.testing.expectEqual(@as(f32, 5), len);
}

test "vfs: init + shutdown + stats" {
    const vfs = zigine.asset.Vfs;
    try vfs.init(null);
    defer vfs.shutdown();
    const s = vfs.stats();
    try std.testing.expectEqual(@as(i64, 0), s.total_bytes_read);
}

test "vfs: non-existent file" {
    const vfs = zigine.asset.Vfs;
    try vfs.init(null);
    defer vfs.shutdown();
    try std.testing.expect(!vfs.exists("nonexistent_zigine_test_file.txt"));
    const i = vfs.info("nonexistent_zigine_test_file.txt");
    try std.testing.expect(!i.exists);
}

test "vma: allocator returns error without VMA" {
    const vma = zigine.render.vma;
    const result = vma.Allocator.create(0, 0, 0);
    try std.testing.expectError(error.VmaNotAvailable, result);
}

test "vma: buffer create info defaults" {
    const vma = zigine.render.vma;
    const ci = vma.BufferCreateInfo{
        .size = 1024,
        .usage_flags = 0x20,
    };
    try std.testing.expectEqual(@as(u64, 1024), ci.size);
    try std.testing.expectEqual(vma.MemoryUsage.gpu_only, ci.memory_usage);
}

test "class: Java-style inheritance with virtual dispatch" {
    // Animal is abstract; Dog extends Animal and overrides speak()
    const Animal = struct {
        name: []const u8,
        pub const VTable = struct {
            speak: *const fn (*anyopaque) []const u8,
        };
        pub fn describe(self: *const @This()) []const u8 {
            return self.name;
        }
        pub fn speakVirtual(self: *@This(), vtable: *const VTable) []const u8 {
            return vtable.speak(@ptrCast(self));
        }
    };

    const Dog = struct {
        base: Animal,
        breed: []const u8,
        pub fn init(name: []const u8, breed: []const u8) @This() {
            return .{ .base = .{ .name = name }, .breed = breed };
        }
        pub fn speak(_: *const @This()) []const u8 {
            return "Woof!";
        }
        pub const vtable = Animal.VTable{
            .speak = @ptrCast(&speak),
        };
        pub fn asAnimal(self: *@This()) *Animal {
            return &self.base;
        }
    };

    var dog = Dog.init("Rex", "Labrador");

    // Inherited non-virtual method (super call)
    try std.testing.expectEqualStrings("Rex", dog.base.describe());

    // Overridden method (direct call)
    try std.testing.expectEqualStrings("Woof!", dog.speak());

    // Virtual dispatch through base pointer (polymorphism)
    const animal = dog.asAnimal();
    try std.testing.expectEqualStrings("Woof!", animal.speakVirtual(&Dog.vtable));

    // Verify fields are accessible
    try std.testing.expectEqualStrings("Labrador", dog.breed);
    try std.testing.expectEqualStrings("Rex", dog.base.name);
}

test {
    // Referencia explicita al modulo: sin esto, `zig build test` solo corre los tests
    // definidos en este fichero y ni el bloque `test` de zigine.zig ni los de src/gen/
    // llegan a analizarse. Con esta linea, los 23 tests del engine mas los 7 del
    // generador se ejecutan.
    _ = @import("zigine");
}

// ---------- Seam engine <-> MCP-Material (src/gen/) ----------
//
// Estos tests no son decorativos: son los que enganchan `zigine.gen` al grafo de analisis.
// Sin ellos, `pub const gen` de zigine.zig nunca llega a evaluarse (el compilador solo
// analiza lo que se usa) y los 7 tests de src/gen/texture/generator_test.zig no se ejecutan:
// la suite reportaba 23/23 dando por bueno un generador que no se estaba probando.

test "gen: GenerateContext se construye y el trait se implementa" {
    const ctx = zigine.gen.mod.GenerateContext{
        .io = std.testing.io,
        .seed = 42,
        .width = 8,
        .height = 8,
        .allocator = std.testing.allocator,
    };
    try std.testing.expectEqual(@as(u32, 8), ctx.width);
    try std.testing.expectEqual(@as(u64, 42), ctx.seed);
}

test "gen: TextureGeneratorNode via trait produce albedo y normal del tamano pedido" {
    const gen = zigine.gen;

    var node = gen.mod.TextureGeneratorNode{};
    defer node.deinit();
    const iface = gen.mod.toGeneratorNode(&node);

    try std.testing.expectEqualStrings("TextureGenerator (albedo+normal)", iface.call("name", .{}));

    var ctx = gen.mod.GenerateContext{
        .io = std.testing.io,
        .seed = 42,
        .width = 8,
        .height = 8,
        .allocator = std.testing.allocator,
        .octaves = 2,
    };
    try iface.call("generate", .{&ctx});

    const res = node.last_result.?;
    try std.testing.expectEqual(@as(u32, 8 * 8 * 4), res.albedo.len);
    try std.testing.expectEqual(@as(u32, 8 * 8 * 4), res.normal.len);

    // Determinismo: mismo seed, mismo contenido.
    var node2 = gen.mod.TextureGeneratorNode{};
    defer node2.deinit();
    const iface2 = gen.mod.toGeneratorNode(&node2);
    var ctx2 = gen.mod.GenerateContext{
        .io = std.testing.io,
        .seed = 42,
        .width = 8,
        .height = 8,
        .allocator = std.testing.allocator,
        .octaves = 2,
    };
    try iface2.call("generate", .{&ctx2});
    try std.testing.expectEqualSlices(u8, res.albedo, node2.last_result.?.albedo);
}

test "gen: TerrainGeneratorNode via trait produce malla con indices coherentes" {
    const gen = zigine.gen;

    var node = gen.mod.TerrainGeneratorNode{};
    defer node.deinit();
    const iface = gen.mod.toTerrainNode(&node);

    try std.testing.expectEqualStrings("TerrainGenerator (heightmap→mesh)", iface.call("name", .{}));

    var ctx = gen.mod.GenerateContext{
        .io = std.testing.io,
        .seed = 7,
        .resolution = 8,
        .allocator = std.testing.allocator,
    };
    try iface.call("generate", .{&ctx});

    const mesh = node.last_mesh.?;
    try std.testing.expectEqual(@as(usize, 8 * 8), mesh.vertices.len);
    try std.testing.expect(mesh.indices.len > 0);
    try std.testing.expectEqual(@as(usize, 0), mesh.indices.len % 3);
    // Todo indice debe estar dentro del rango de vertices.
    for (mesh.indices) |idx| try std.testing.expect(idx < mesh.vertices.len);
}
