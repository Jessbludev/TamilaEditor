//! Viewport 3D: carga HMF en un hilo, anima y aplica skinning en CPU.
const std = @import("std");
const c = @import("c");
const hmf = @import("hmf");
const ktx2 = @import("hmf_ktx2");

const gpa = std.heap.c_allocator;
const Image = struct { pixels: []u8 = &.{}, w: c_int = 0, h: c_int = 0 };

var state = std.atomic.Value(u8).init(0); // 0 sin modelo, 1 cargando, 2 decodificado, 3 listo, 4 error
var asset: hmf.Asset = undefined;
var images: []Image = &.{};
var pose: []hmf.Bone = &.{};
var verts: [256][]f32 = undefined;
var mesh_count: usize = 0;
var center: [3]f32 = .{ 0, 0, 0 };
var radius: f32 = 1;
var yaw: f32 = 0.5;
var pitch: f32 = 0.1;
var zoom: f32 = 1;
var time: f32 = 0;
var playing: c_int = 1;
var name_buf: [128]u8 = undefined;
var name: []const u8 = "sin modelo";
var tris: usize = 0;
var selected: usize = 0;

/// Lanza la carga sin bloquear la UI. Un modelo por sesión.
pub fn open(io: std.Io, path: []const u8) void {
    if (state.load(.acquire) != 0) return;
    name = std.fmt.bufPrint(&name_buf, "{s}", .{std.fs.path.basename(path)}) catch "modelo";
    state.store(1, .release);
    // Ángulo inicial opcional (radianes), útil para capturas.
    if (std.c.getenv("TAMILA_YAW")) |v| yaw = std.fmt.parseFloat(f32, std.mem.span(v)) catch yaw;
    const t = std.Thread.spawn(.{}, worker, .{ io, path }) catch {
        state.store(4, .release);
        return;
    };
    t.detach();
}

fn worker(io: std.Io, path: []const u8) void {
    load(io, path) catch |err| {
        std.debug.print("[viewport] {s}: {s}\n", .{ path, @errorName(err) });
        state.store(4, .release);
        return;
    };
    state.store(2, .release);
}

fn load(io: std.Io, path: []const u8) !void {
    const data = try std.Io.Dir.cwd().readFileAlloc(io, path, gpa, .limited(512 << 20));
    defer gpa.free(data);
    asset = try hmf.load(gpa, data);
    pose = try gpa.dupe(hmf.Bone, asset.bones);
    images = try gpa.alloc(Image, asset.textures.len);
    @memset(images, .{});
    // Solo las texturas de color base.
    for (asset.materials) |m| {
        const i = m.textures[0];
        if (i >= images.len or images[i].pixels.len != 0) continue;
        const tex = asset.textures[i];
        if (tex.format == .ktx2) {
            const info = try ktx2.info(tex.bytes, 0);
            images[i] = .{ .pixels = try ktx2.transcode(gpa, tex.bytes, 0, .rgba8), .w = @intCast(info.width), .h = @intCast(info.height) };
        } else {
            var w: c_int = 0;
            var h: c_int = 0;
            const p = c.tamila_img_decode(tex.bytes.ptr, @intCast(tex.bytes.len), &w, &h) orelse return error.BadImage;
            images[i] = .{ .pixels = p[0..@intCast(w * h * 4)], .w = w, .h = h };
        }
    }
}

fn oct(v: [2]i8) [3]f32 {
    var x = @as(f32, @floatFromInt(v[0])) / 127;
    var y = @as(f32, @floatFromInt(v[1])) / 127;
    const z = 1 - @abs(x) - @abs(y);
    if (z < 0) {
        const ox = x;
        x = (1 - @abs(y)) * std.math.sign(ox);
        y = (1 - @abs(ox)) * std.math.sign(y);
    }
    return .{ x, y, z };
}

/// Skinning lineal. O(vértices). Los morphs quedan en peso 0.
fn skin(mesh: hmf.Mesh, palette: anytype, out: []f32) void {
    for (mesh.vertices, 0..) |v, i| {
        var p: [3]f32 = undefined;
        for (0..3) |k| p[k] = mesh.center[k] + mesh.half_extent[k] * @as(f32, @floatFromInt(v.pos[k])) / 32767;
        const n = oct(v.normal);
        const o = out[i * 8 ..][0..8];
        @memset(o[0..6], 0);
        var total: f32 = 0;
        for (v.joints, v.weights) |j, wb| {
            if (wb == 0 or j >= asset.bones.len) continue;
            const w = @as(f32, @floatFromInt(wb)) / 255;
            const m = palette[j];
            total += w;
            for (0..3) |r| {
                o[r] += w * (m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]);
                o[3 + r] += w * (m[r] * n[0] + m[4 + r] * n[1] + m[8 + r] * n[2]);
            }
        }
        if (total == 0) {
            o[0..3].* = p;
            o[3..6].* = n;
        }
        for (0..2) |k| o[6 + k] = mesh.uv_min[k] + mesh.uv_size[k] * @as(f32, @floatFromInt(v.uv[k])) / 65535;
    }
}

fn pose_and_skin() void {
    @memcpy(pose, asset.bones);
    if (asset.animations.len > 0) hmf.sample(asset.animations[0], time, pose);
    var world: [256]hmf.Mat4 = undefined;
    var palette: [256]hmf.Mat4 = undefined;
    hmf.skinMatrices(pose, &world, &palette);
    for (asset.meshes[0..mesh_count], 0..) |mesh, i| {
        skin(mesh, &palette, verts[i]);
        c.tamila_vp_update(@intCast(i), verts[i].ptr);
    }
}

/// Sube a la GPU (solo el hilo de UI toca GL).
fn upload() !void {
    var textures: [256]c_uint = @splat(0);
    for (images[0..@min(images.len, 256)], 0..) |img, i| {
        if (img.pixels.len != 0) textures[i] = c.tamila_vp_texture(img.pixels.ptr, img.w, img.h);
    }
    mesh_count = @min(asset.meshes.len, 256);
    for (asset.meshes[0..mesh_count], 0..) |mesh, i| {
        const count = switch (mesh.indices) {
            inline else => |s| s.len,
        };
        const idx = try gpa.alloc(c_uint, count);
        defer gpa.free(idx);
        switch (mesh.indices) {
            inline else => |s| for (s, idx) |src, *dst| {
                if (src >= mesh.vertices.len) return error.BadIndex;
                dst.* = src;
            },
        }
        var color: [4]f32 = .{ 1, 1, 1, 1 };
        var tex: c_uint = 0;
        if (mesh.material) |m| if (m < asset.materials.len) {
            color = asset.materials[m].base_color;
            const t = asset.materials[m].textures[0];
            if (t < images.len and t < 256) tex = textures[t];
        };
        verts[i] = try gpa.alloc(f32, mesh.vertices.len * 8);
        _ = c.tamila_vp_mesh(@intCast(mesh.vertices.len), idx.ptr, @intCast(count), tex, &color);
        tris += count / 3;
    }
    pose_and_skin();
    var lo: [3]f32 = @splat(std.math.inf(f32));
    var hi: [3]f32 = @splat(-std.math.inf(f32));
    for (verts[0..mesh_count]) |v| {
        var i: usize = 0;
        while (i < v.len) : (i += 8) for (0..3) |k| {
            lo[k] = @min(lo[k], v[i + k]);
            hi[k] = @max(hi[k], v[i + k]);
        };
    }
    for (0..3) |k| center[k] = (lo[k] + hi[k]) / 2;
    radius = @max(hi[0] - lo[0], @max(hi[1] - lo[1], hi[2] - lo[2])) / 2;
}

pub fn draw(ui: ?*c.TamilaUi) void {
    if (state.load(.acquire) == 2) {
        if (upload()) |_| state.store(3, .release) else |_| state.store(4, .release);
    }
    const s = state.load(.acquire);
    if (s != 3) {
        c.tamila_ui_text(ui, switch (s) {
            1 => "Cargando modelo...",
            4 => "No se pudo cargar el modelo (ver consola)",
            else => "Arranca con: tamila-editor modelo.hmf",
        });
        return;
    }
    _ = c.tamila_ui_checkbox(ui, "Animar", &playing);
    c.tamila_ui_same_line(ui);
    if (c.tamila_ui_button(ui, "Girar 180")) yaw += std.math.pi;
    c.tamila_ui_same_line(ui);
    var buf: [256]u8 = undefined;
    const info = std.fmt.bufPrintSentinel(&buf, "{s} | {d} mallas | {d} tris | {d} huesos | {d} anim", .{ name, mesh_count, tris, asset.bones.len, asset.animations.len }, 0) catch return;
    c.tamila_ui_text(ui, info.ptr);
    c.tamila_vp_draw(&center, radius, &yaw, &pitch, &zoom);
}

fn line(ui: ?*c.TamilaUi, comptime fmt: []const u8, args: anytype) void {
    var buf: [256]u8 = undefined;
    const t = std.fmt.bufPrintSentinel(&buf, fmt, args, 0) catch return;
    c.tamila_ui_text(ui, t.ptr);
}

fn ready(ui: ?*c.TamilaUi) bool {
    if (state.load(.acquire) == 3) return true;
    c.tamila_ui_text(ui, "Sin modelo cargado");
    return false;
}

/// Jerarquía de huesos (el padre siempre precede al hijo). O(huesos).
pub fn drawOutliner(ui: ?*c.TamilaUi) void {
    if (!ready(ui)) return;
    line(ui, "{s}", .{name});
    c.tamila_ui_separator(ui);
    var depth: [256]u8 = @splat(0);
    for (asset.bones[0..@min(asset.bones.len, 256)], 0..) |bone, i| {
        if (bone.parent >= 0 and bone.parent < i) depth[i] = depth[@intCast(bone.parent)] +| 1;
        var buf: [256]u8 = undefined;
        const pad = "                        "[0..@min(depth[i], 24)];
        const label = std.fmt.bufPrintSentinel(&buf, "{s}{s}##{d}", .{ pad, bone.name, i }, 0) catch continue;
        if (c.tamila_ui_selectable(ui, label.ptr, selected == i)) selected = i;
    }
}

pub fn drawInspector(ui: ?*c.TamilaUi) void {
    if (!ready(ui)) return;
    line(ui, "Mallas      {d}", .{mesh_count});
    line(ui, "Triangulos  {d}", .{tris});
    line(ui, "Materiales  {d}", .{asset.materials.len});
    line(ui, "Texturas    {d}", .{asset.textures.len});
    if (selected >= asset.bones.len) return;
    c.tamila_ui_separator(ui);
    line(ui, "Hueso {d}: {s}", .{ selected, asset.bones[selected].name });
    line(ui, "Padre  {d}", .{asset.bones[selected].parent});
}

/// Pose actual del hueso seleccionado (local).
pub fn drawTransform(ui: ?*c.TamilaUi) void {
    if (!ready(ui) or selected >= pose.len) return;
    const b = pose[selected];
    line(ui, "{s}", .{b.name});
    line(ui, "Posicion  {d:.3} {d:.3} {d:.3}", .{ b.translation[0], b.translation[1], b.translation[2] });
    line(ui, "Rotacion  {d:.3} {d:.3} {d:.3} {d:.3}", .{ b.rotation[0], b.rotation[1], b.rotation[2], b.rotation[3] });
    line(ui, "Escala    {d:.3} {d:.3} {d:.3}", .{ b.scale[0], b.scale[1], b.scale[2] });
}

pub fn drawTimeline(ui: ?*c.TamilaUi) void {
    if (!ready(ui)) return;
    if (asset.animations.len == 0) {
        c.tamila_ui_text(ui, "Este modelo no trae animaciones");
        return;
    }
    const anim = asset.animations[0];
    line(ui, "Clip: {s}  |  {d:.2} s  |  {d} pistas", .{ if (anim.name.len > 0) anim.name else "(sin nombre)", anim.duration, anim.tracks.len });
    _ = c.tamila_ui_checkbox(ui, "Reproducir", &playing);
    if (c.tamila_ui_slider_float(ui, "Tiempo (s)", &time, 0, anim.duration)) {
        playing = 0;
        pose_and_skin();
    }
}

/// Avanza la animación una vez por frame, aunque el Viewport esté oculto.
pub fn tick() void {
    if (state.load(.acquire) != 3 or playing == 0 or asset.animations.len == 0) return;
    const d = asset.animations[0].duration;
    time = if (d > 0) @mod(time + 1.0 / 60.0, d) else 0;
    pose_and_skin();
}

pub fn modelName() []const u8 {
    return name;
}

/// O(M) por frame con M = materiales del modelo; un registro y cuatro componentes por material.
pub fn drawMaterial(ui: ?*c.TamilaUi) void {
    if (!ready(ui)) return;
    for (asset.materials, 0..) |m, i| {
        const k = m.base_color;
        line(ui, "{d}: color base {d:.2} {d:.2} {d:.2} {d:.2}", .{ i, k[0], k[1], k[2], k[3] });
    }
}

/// O(A + S) por frame con A = clips y S = bytes totales de sus nombres.
pub fn drawRig(ui: ?*c.TamilaUi) void {
    if (!ready(ui)) return;
    line(ui, "Huesos  {d}", .{asset.bones.len});
    line(ui, "Clips   {d}", .{asset.animations.len});
    for (asset.animations) |a| line(ui, "  {s}  {d:.2} s", .{ if (a.name.len > 0) a.name else "(sin nombre)", a.duration });
}
