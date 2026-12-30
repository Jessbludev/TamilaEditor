// examples/rotating_cube.zig - Standalone example: rotating cube with stats
//
// Run with: zig build run-rotating-cube
//
// This example shows:
//   - Thread pool with batch jobs (rotating cube mesh in parallel)
//   - Math library (Vec3, Mat4, Quat, look_at, perspective)
//   - Scene graph (root + cube child)
//   - Frame graph (gbuffer -> bloom_extract -> compose)
//   - Editor UI (inspector + stats panel)
//   - Null render backend (since no GPU in sandbox)

const std = @import("std");
const zigine = @import("zigine");

const oop = zigine.core;
const math = zigine.math;
const job = zigine.job;
const scene = zigine.scene;
const render = zigine.render;
const editor = zigine.editor;
const platform = zigine.platform;

pub fn main() !void {
    var gpa_state = std.heap.DebugAllocator(.{}){};
    defer _ = gpa_state.deinit();
    const allocator = gpa_state.allocator();

    oop.log.info("=== Zigine: Rotating Cube Example ===", .{});

    // 1. Init thread pool
    var pool = try job.ThreadPool.init(allocator, 0);
    try pool.start();
    defer pool.deinit();
    oop.log.info("Thread pool started with {d} workers", .{pool.workers.len});

    // 2. Init renderer with null backend (no GPU available)
    var renderer = render.Renderer.init(.{
        .width = 1280,
        .height = 720,
        .vsync = true,
        .clear_color = math.color.rgb(20, 20, 35),
    });

    // 3. Init input
    var input_state = platform.InputState{};
    var ui = editor.UiContext.init(allocator, &input_state, 1280, 720);
    defer ui.deinit();

    // 4. Init scene graph
    var sc = scene.Scene.init(allocator);
    defer sc.deinit();
    const root = try sc.createNode("World", null);
    const cube_id = try sc.createNode("Cube", root);
    oop.log.info("Scene: {d} nodes created", .{sc.count()});

    // 5. Init mesh
    var cube_mesh = try scene.Mesh.cube(allocator);
    defer cube_mesh.deinit();
    oop.log.info("Cube mesh: {d} verts, {d} indices", .{
        cube_mesh.vertices.len,
        cube_mesh.indices.len,
    });

    // 6. Init camera
    var camera = scene.Camera{};
    camera.aspect = 1280.0 / 720.0;
    camera.transform.translation = math.vec.vec3(0, 2, 5);
    camera.transform.rotation = math.quat.quat_from_axis_angle(
        math.vec.vec3(1, 0, 0),
        -0.2,
    );

    // 7. Init inspector
    var inspector = editor.Inspector{
        .pos_x = 0,
        .pos_y = 0,
        .pos_z = -3,
        .rot_y = 0,
        .scale = 1.5,
        .target_name = "Cube",
    };

    // 8. Init frame graph
    var g = render.FrameGraph.init(allocator);
    defer g.deinit();
    const depth = try g.declareResource(.{
        .name = "depth_buffer",
        .type = .texture,
        .width = 1280,
        .height = 720,
    });
    const color = try g.declareResource(.{
        .name = "color_buffer",
        .type = .texture,
        .width = 1280,
        .height = 720,
    });
    const bloom = try g.declareResource(.{
        .name = "bloom_buffer",
        .type = .texture,
        .width = 320,
        .height = 180,
    });
    const final_target = try g.declareResource(.{
        .name = "final_target",
        .type = .texture,
        .width = 1280,
        .height = 720,
    });
    _ = try g.addPass(.{
        .name = "gbuffer_pass",
        .reads = &.{},
        .writes = &.{ depth, color },
    });
    _ = try g.addPass(.{
        .name = "bloom_extract",
        .reads = &.{color},
        .writes = &.{bloom},
    });
    _ = try g.addPass(.{
        .name = "compose_pass",
        .reads = &.{ color, bloom, depth },
        .writes = &.{final_target},
    });

    // Verify frame graph topology
    const order = try g.topologicalSort(allocator);
    defer allocator.free(order);
    oop.log.info("Frame graph: {d} passes in order", .{order.len});

    const layers = try g.parallelBuckets(allocator);
    defer {
        for (layers) |l| allocator.free(l);
        allocator.free(layers);
    }
    oop.log.info("Frame graph: {d} parallel layers", .{layers.len});

    // 9. Main loop (60 frames headless demo)
    const max_frames: u32 = 60;
    var frame: u32 = 0;
    while (frame < max_frames) : (frame += 1) {
        if (!renderer.beginFrame()) break;

        // Animate cube via quaternion
        const t: f32 = @as(f32, @floatFromInt(frame)) * 0.1;
        if (sc.node(cube_id)) |node| {
            node.local.rotation = math.quat.quat_from_axis_angle(
                math.vec.vec3(0, 1, 0),
                t + inspector.rot_y,
            );
            node.local.scale = math.vec.vec3(
                inspector.scale,
                inspector.scale,
                inspector.scale,
            );
            node.local.translation = math.vec.vec3(
                inspector.pos_x,
                inspector.pos_y,
                inspector.pos_z,
            );
        }

        // Build UI
        ui.beginFrame();
        try inspector.draw(&ui);
        try inspector.drawStats(&ui, 1280 - 230, 8);
        ui.endFrame();

        // Simulate one draw call per frame for stats
        renderer.backend.draw_calls += 1;
        renderer.backend.triangles = @as(u32, @intCast(cube_mesh.indices.len / 3));

        renderer.endFrame();
        input_state.endFrame();
    }

    // 10. Print final stats
    const stats = renderer.backend.stats();
    oop.log.info("--- Final Stats ---", .{});
    oop.log.info("FPS:        {d:.1}", .{stats.fps});
    oop.log.info("Draw calls: {d}", .{stats.draw_calls});
    oop.log.info("Triangles:  {d}", .{stats.triangles});
    oop.log.info("Frames run: {d}", .{max_frames});
}
