# Zigine

A minimal optimization-oriented game engine framework built on **Zig 0.16.0** with **C++** as a complementary language for GPU drivers and asset utilities.

> Zigine emulates **full-Java OOP** (interface + dynamic dispatch + RTTI) combined with **Kotlin-style type safety** (nullable, sealed classes, exhaustive `when()`, extension functions, smart casts) using Zig's comptime metaprogramming. The GPU backend (Vulkan 1.3 + VMA) and the VFS (PhysicsFS) live in C++; the gameplay layer lives in Zig.

## Features

### Core OOP (Java + Kotlin style)
- **Trait-based interfaces** (`src/core/oop.zig`): `DefineTrait` + `implStruct` + `Trait.Interface` with comptime-built vtables, dynamic dispatch, RTTI via `TypeId`.
- **Kotlin-style `Nullable(T)`** (`src/core/nullable.zig`): type-safe optionals with `unwrap()`, `unwrapOr()`, `map()`, `flatMap()`, `ifLet()`, `orElse()` — no `!!` style panics on the happy path.
- **Kotlin-style `Sealed(union)`** (`src/core/sealed.zig`): closed hierarchies with exhaustive `when()` dispatch — missing variants trigger comptime errors.
- **Extension functions** (`src/core/extend.zig`): add methods to library types (`Vec3`, `String`, ...) without modifying their source.
- **Smart casts**: `iface.as(T)` returns `Nullable(*T)` (Kotlin `as?`); `iface.is(T)` returns bool (Kotlin `is`); `iface.cast(T)` panics on mismatch (Kotlin `as`).

### Asset Pipeline (VFS)
- **Virtual File System** (`src/asset/vfs.zig` + `cpp/drivers/vfs_driver.cpp`): transparent access to assets inside ZIP / 7z / PAK archives via **PhysicsFS**. Develop with loose files, ship with a single archive — no code changes.
- **Graceful fallback**: when PhysicsFS is not vendored, VFS falls back to direct stdio (loose files only), same API.
- **Asset cache** (`src/asset/pipeline.zig`): interning + dedup by path.
- **Image loader** (`cpp/utils/image_loader.cpp`): wraps `stb_image` (PNG/JPG/BMP/etc).
- **Mesh loader** (`cpp/utils/mesh_loader.cpp`): wraps `tinyobjloader` (OBJ files).

### GPU Memory Management (VMA)
- **VMA integration** (`src/render/vma.zig` + `cpp/drivers/vma_allocator.cpp`): wraps **VulkanMemoryAllocator** from GPUOpen. VMA automatically picks the optimal memory type, manages blocks/alignments, supports persistent mapping.
- **Buffer/Image allocation** via `Allocator.createBuffer()` / `createImage()`.
- **Mapping** via `mapMemory()` / `unmapMemory()`.
- **Statistics** via `stats()` (device-local vs host-visible bytes).
- **Graceful fallback**: when VMA/Vulkan is not vendored, all ops return `VmaError.VmaNotAvailable`.

### Render Core
- **Vulkan 1.3 backend** (`cpp/drivers/vulkan_driver.cpp`): owns all Vulkan state. Loads `libvulkan` dynamically via `dlopen`/`LoadLibrary`.
- **Frame graph** (`src/render/frame_graph.zig`): DAG of render passes with topological sort and parallel bucketing (independent passes dispatch concurrently on the thread pool).
- **Null backend** for headless tests (no GPU required).

### Engine Systems
- **SIMD math** (`src/math/`): `Vec2/3/4`, `Mat4`, `Quat`, `AABB`, `Color` using `@Vector` for hardware SIMD. GLSL on the GPU side.
- **Thread pool with work stealing** (`src/job/pool.zig`): per-worker SPMC queues, owner pops LIFO, stealers steal FIFO, atomic counters for sync.
- **SDL3 platform driver** (`cpp/drivers/sdl_driver.cpp`): window + input. Falls back to stub when SDL3 is missing.
- **Immediate-mode editor UI** (`src/editor/ui.zig`): ImGui-style buttons, sliders, checkboxes, panels. No external deps.
- **Scene graph** (`src/scene/`): nodes with TRS transforms, cameras (perspective/ortho), cube mesh primitive.

## Project Layout

```
zigine/
├── build.zig                   # Zig build script (C++ libraries + exe + tests)
├── build.zig.zon               # Manifest
├── src/
│   ├── zigine.zig              # Engine root module (re-exports everything)
│   ├── main.zig                # Editor demo entry point
│   ├── core/                   # OOP, memory, logging, strings, Result
│   ├── math/                   # Vec, Mat, Quat, AABB, Color, Transform
│   ├── job/                    # Thread pool + work stealing + counter
│   ├── platform/               # Window, Input, Events (SDL3-backed)
│   ├── render/                 # Backend trait, device, swapchain, pipeline,
│   │                           #   buffer, image, frame_graph, renderer, shader
│   ├── scene/                  # Scene graph, Node, Camera, Mesh
│   ├── asset/                  # Asset cache, image_loader, mesh_loader
│   └── editor/                 # Immediate-mode UI + inspector
├── cpp/
│   ├── drivers/                # Vulkan driver, SDL3 driver (C ABI for Zig)
│   └── utils/                  # stb_image + tinyobjloader wrappers (C ABI)
│   └── third_party/            # Place vendored stb_image, SDL3, Vulkan headers here
├── shaders/                    # GLSL shaders (basic, grid, line)
├── tests/                      # Aggregated test suite
└── README.md
```

## Build & Run

```bash
# Run the editor demo (headless if no GPU/SDL3)
zig build run

# Run unit tests (15 tests covering OOP, math, jobs, frame graph, scene, UI)
zig build test

# Compile GLSL shaders to SPIR-V (requires glslangValidator in PATH)
zig build shaders

# Release build
zig build -Doptimize=ReleaseFast
```

## Adding Vulkan / SDL3 / stb_image

Place the following files under `cpp/third_party/`:

| File | Source |
|------|--------|
| `stb_image.h` | https://github.com/nothings/stb |
| `tinyobjloader.h` | https://github.com/tinyobjloader/tinyobjloader |
| `vk_mem_alloc.h` | https://github.com/GPUOpen-LibrariesAndSDK/VulkanMemoryAllocator |
| `vulkan/include/vulkan/vulkan.h` | https://github.com/KhronosGroup/Vulkan-Headers |
| `SDL3/include/SDL3/SDL.h` | https://github.com/libsdl-org/SDL |

The C++ drivers use `__has_include(...)` to detect them. When absent, drivers fall back to stubs; the Zig engine still compiles and runs in headless mode.

## OOP Pattern: How to Define and Implement a Trait

```zig
const oop = @import("zigine").core;

// 1. Define the trait (a struct of function-pointer fields)
const Drawable = oop.DefineTrait(struct {
    draw: *const fn (*anyopaque, *RenderContext) void,
    bounds: *const fn (*anyopaque) AABB,
});

// 2. Implement the trait for a concrete struct
const Circle = struct {
    radius: f32,
    pub fn draw(self: *Circle, ctx: *RenderContext) void { ... }
    pub fn bounds(self: *Circle) AABB { ... }
};

const CircleDrawable = oop.implStruct(Drawable, Circle);

// 3. Use polymorphically
var c = Circle{ .radius = 2 };
const iface = CircleDrawable.to_interface(&c);

iface.call("draw", .{&ctx});              // dynamic dispatch
const bounds = iface.call("bounds", .{});
if (iface.is(Circle)) {                   // instanceof
    const typed = iface.cast(Circle).?;   // downcast
}
```

## Job System Example

```zig
const job = @import("zigine").job;

var pool = try job.ThreadPool.init(allocator, 4);
try pool.start();            // spawn worker threads (call AFTER pool is at final address)
defer pool.deinit();

var counter = job.Counter.init(0);
for (work_items) |w| {
    counter.increment();
    pool.schedule(.{
        .run_fn = myRunFn,
        .instance = @ptrCast(w),
        .counter = &counter,
    });
}

pool.wait(&counter);  // blocks until counter reaches 0, stealing jobs in the meantime
```

## Frame Graph Example

```zig
const fg = zigine.render.frame_graph.FrameGraph;
var g = fg.init(allocator);
defer g.deinit();

const depth = try g.declareResource(.{ .name = "depth", .type = .texture, .width = 1920, .height = 1080 });
const color = try g.declareResource(.{ .name = "color", .type = .texture, .width = 1920, .height = 1080 });
const bloom = try g.declareResource(.{ .name = "bloom", .type = .texture, .width = 480, .height = 270 });

_ = try g.addPass(.{ .name = "gbuffer", .reads = &.{}, .writes = &.{ depth, color } });
_ = try g.addPass(.{ .name = "bloom_extract", .reads = &.{color}, .writes = &.{bloom} });
_ = try g.addPass(.{ .name = "compose", .reads = &.{ color, bloom, depth }, .writes = &.{color} });

// Independent passes (e.g., two compute passes writing different buffers)
// get bucketed into the same parallel layer.
const layers = try g.parallelBuckets(allocator);
for (layers) |layer| {
    // Dispatch all passes in this layer concurrently on the thread pool.
}
```

## Design Decisions

- **Zig owns the engine core** (math, scene, job, editor, asset pipeline). No C++ in the gameplay layer.
- **C++ owns the driver code** (Vulkan, SDL3, stb_image, tinyobjloader). This matches real-world engines where platform-specific code is C++ and the engine is higher-level.
- **No `usingnamespace`** (removed in Zig 0.16): explicit `pub const X = ...` re-exports in `src/zigine.zig`.
- **No `pub fn init(allocator) Self` pattern that captures self address** (lifetime bug); use `init` + `start` to ensure pointer stability.
- **Direct function pointers in the hot path** (`JobSlot.run_fn`): the trait Interface is used for ergonomics at the API boundary, but the job hot path stores a direct `*const fn(*anyopaque) void` to avoid vtable indirection.
- **Graceful degradation**: every optional dependency (`libvulkan`, SDL3, stb_image, tinyobjloader) is detected via `__has_include` and `dlopen`; the engine always compiles and runs.

## Test Suite

22 tests cover the engine core:

| Area | Tests |
|------|-------|
| Math | vec3 dot/normalize/reflect/lerp, mat4 perspective/translate/transpose, quat slerp/rotation, AABB merge/intersects, color roundtrip |
| OOP (Java) | trait dynamic dispatch, RTTI instanceof / cast |
| OOP (Kotlin) | Nullable unwrap/unwrapOr/orElse/map/flatMap/ifLet, Sealed exhaustive `when()`, extension functions |
| Jobs | thread pool executes batch of 50 jobs across 2 workers |
| Frame graph | topological sort, cycle detection, parallel buckets |
| VFS | init/shutdown/stats, non-existent file |
| VMA | allocator returns VmaNotAvailable without VMA vendored, BufferCreateInfo defaults |
| Renderer | init + begin/end frame |
| Scene | create + traverse nodes |
| Editor | immediate-mode UI builds draw list |
| Mesh | cube primitive (8 verts / 36 indices) |
| Memory | scoped allocator tracks allocations |
| Asset | interner dedup |

Run with: `zig build test --summary all`

## License

MIT. See headers in each file.
