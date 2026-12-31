// main.zig — punto de entrada TamilaEditor Lab.
// Shell C++/ImGui por C ABI; lógica y estado de paneles en Zig.
// BIG O por frame: O(paneles visibles); compile ShaderForge en worker separado.
// Política: cero logs y cero telemetría de uso o rendimiento.

const std = @import("std");
// Módulo generado por "zig translate-c" sobre editor/imgui_bridge.h (ver build.zig).
const c = @import("c");
const panels = @import("panels.zig");
const shaderforge = @import("shaderforge.zig");
const viewport = @import("viewport.zig");
const ide_host = @import("ide/host.zig");

/// Bucle principal del editor.
/// O(paneles visibles) por frame = O(1) con los 18 docks actuales.
pub fn main(init: std.process.Init) !void {
    const max_frames: u64 = if (init.environ_map.get("TAMILA_MAX_FRAMES")) |v|
        std.fmt.parseInt(u64, v, 10) catch 0
    else
        0;

    const ui = c.tamila_ui_create("Tamila", 1600, 900);
    if (ui == null) return;
    defer c.tamila_ui_destroy(ui);

    var shader_panel: shaderforge.Panel = .{};
    try shader_panel.init(init.io);
    defer shader_panel.deinit(init.io);

    var args = init.minimal.args.iterate();
    _ = args.next();
    const ide = try std.heap.c_allocator.create(ide_host.Ide);
    ide.* = .{};
    defer {
        ide.deinit();
        std.heap.c_allocator.destroy(ide);
    }
    var focus_code = false;
    while (args.next()) |path| {
        if (std.mem.endsWith(u8, path, ".goose")) {
            ide.open(init.io, path);
            focus_code = true;
        } else viewport.open(init.io, path);
    }
    const shot = init.environ_map.get("TAMILA_SHOT");
    var shot_z: [512]u8 = undefined;

    var frames: u64 = 0;
    var asking = false;
    var quit = false;
    while (!quit) {
        if (c.tamila_ui_should_close(ui)) {
            if (!ide.dirty) break;
            c.tamila_ui_cancel_close(ui);
            asking = true;
        }
        _ = c.tamila_ui_frame_begin(ui);
        c.tamila_ui_build_dock_layout(ui);
        panels.drawFrame(ui, &shader_panel, init.io);
        ide.poll();
        viewport.tick();
        ide.drawCode(ui, init.io);
        ide.drawProblems(ui);
        ide.drawBuild(ui, init.io);
        if (asking) switch (c.tamila_ui_unsaved_dialog()) {
            1 => {
                ide.save(init.io);
                quit = !ide.dirty;
                asking = false;
            },
            2 => quit = true,
            3 => asking = false,
            else => {},
        };
        if (focus_code and frames == 5) {
            c.tamila_ui_focus("Problems");
            c.tamila_ui_focus("Code");
        }
        if (shot) |s| if (frames + 1 == max_frames) {
            if (std.fmt.bufPrintSentinel(&shot_z, "{s}", .{s}, 0)) |z| c.tamila_ui_capture(ui, z.ptr) else |_| {}
        };
        c.tamila_ui_frame_end(ui);
        frames += 1;
        if (max_frames != 0 and frames >= max_frames) break;
    }
}
