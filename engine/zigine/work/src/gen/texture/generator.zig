//! TextureGenerator – albedo + normal map procedural (fase 0).
//!
//! Salida: dos PNG (albedo.png, normal.png) en el directorio indicado.
//! Sin dependencias externas de imagen todavía: escribimos PNG mínimo
//! (RGBA8, sin compresión) para validar el pipeline.

const std = @import("std");
const nodes = @import("nodes.zig");

pub const TextureConfig = struct {
    width: u32 = 256,
    height: u32 = 256,
    seed: u64 = 42,
    frequency: f32 = 0.02,
    octaves: u32 = 5,
    /// Intensidad del normal map (0.0 = plano, 1.0 = fuerte)
    normal_strength: f32 = 1.5,
};

pub const TextureResult = struct {
    albedo: []u8, // RGBA8, length = w*h*4
    normal: []u8, // RGBA8, length = w*h*4
    width: u32,
    height: u32,
    allocator: std.mem.Allocator,

    pub fn deinit(self: *TextureResult) void {
        self.allocator.free(self.albedo);
        self.allocator.free(self.normal);
    }
};

/// Genera albedo (basado en FBM) + normal (derivadas del height).
pub fn generate(allocator: std.mem.Allocator, cfg: TextureConfig) !TextureResult {
    const w = cfg.width;
    const h = cfg.height;
    const pixel_count = w * h;

    var albedo = try allocator.alloc(u8, pixel_count * 4);
    errdefer allocator.free(albedo);
    var normal = try allocator.alloc(u8, pixel_count * 4);
    errdefer allocator.free(normal);

    // Heightmap temporal (f32) para calcular normales
    var height = try allocator.alloc(f32, pixel_count);
    defer allocator.free(height);

    const params = nodes.NoiseParams{
        .seed = cfg.seed,
        .frequency = cfg.frequency,
        .octaves = cfg.octaves,
    };

    // 1. Generar height + albedo
    var y: u32 = 0;
    while (y < h) : (y += 1) {
        var x: u32 = 0;
        while (x < w) : (x += 1) {
            const fx: f32 = @floatFromInt(x);
            const fy: f32 = @floatFromInt(y);
            const n = nodes.fbm2(fx, fy, params);
            const v = nodes.to01(n);
            height[y * w + x] = v;

            // Albedo: gradiente simple tierra → hierba → roca según altura
            const idx = (y * w + x) * 4;
            if (v < 0.35) {
                // agua / tierra oscura
                albedo[idx + 0] = @intFromFloat(30 + v * 80);
                albedo[idx + 1] = @intFromFloat(50 + v * 60);
                albedo[idx + 2] = @intFromFloat(80 + v * 40);
            } else if (v < 0.65) {
                // hierba
                albedo[idx + 0] = @intFromFloat(40 + (v - 0.35) * 60);
                albedo[idx + 1] = @intFromFloat(90 + (v - 0.35) * 100);
                albedo[idx + 2] = @intFromFloat(30 + (v - 0.35) * 40);
            } else {
                // roca / nieve
                const t = (v - 0.65) / 0.35;
                albedo[idx + 0] = @intFromFloat(120 + t * 100);
                albedo[idx + 1] = @intFromFloat(110 + t * 100);
                albedo[idx + 2] = @intFromFloat(100 + t * 110);
            }
            albedo[idx + 3] = 255;
        }
    }

    // 2. Normal map a partir de derivadas del height
    const strength = cfg.normal_strength;
    y = 0;
    while (y < h) : (y += 1) {
        var x: u32 = 0;
        while (x < w) : (x += 1) {
            const xl = if (x == 0) 0 else x - 1;
            const xr = if (x + 1 >= w) w - 1 else x + 1;
            const yt = if (y == 0) 0 else y - 1;
            const yb = if (y + 1 >= h) h - 1 else y + 1;

            const dx = (height[y * w + xr] - height[y * w + xl]) * strength;
            const dy = (height[yb * w + x] - height[yt * w + x]) * strength;

            // Normalizar vector (-dx, -dy, 1)
            const len = @sqrt(dx * dx + dy * dy + 1.0);
            const nx = -dx / len;
            const ny = -dy / len;
            const nz = 1.0 / len;

            const idx = (y * w + x) * 4;
            normal[idx + 0] = @intFromFloat((nx * 0.5 + 0.5) * 255.0);
            normal[idx + 1] = @intFromFloat((ny * 0.5 + 0.5) * 255.0);
            normal[idx + 2] = @intFromFloat((nz * 0.5 + 0.5) * 255.0);
            normal[idx + 3] = 255;
        }
    }

    return TextureResult{
        .albedo = albedo,
        .normal = normal,
        .width = w,
        .height = h,
        .allocator = allocator,
    };
}

/// Escribe un PNG RGBA8 mínimo (sin compresión, filtro None).
/// Suficiente para validar el pipeline; más adelante se usará stb_image_write.
pub fn writePng(io: std.Io, path: []const u8, rgba: []const u8, width: u32, height: u32) !void {
    const file = try std.Io.Dir.cwd().createFile(io, path, .{});
    var off: u64 = 0;
    defer file.close(io);

    // PNG signature
    try file.writePositionalAll(io, &[_]u8{ 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A }, off);
    off += 8;

    // IHDR
    var ihdr: [13]u8 = undefined;
    std.mem.writeInt(u32, ihdr[0..4], width, .big);
    std.mem.writeInt(u32, ihdr[4..8], height, .big);
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type RGBA
    ihdr[10] = 0; // compression
    ihdr[11] = 0; // filter
    ihdr[12] = 0; // interlace
    try writeChunk(io, file, &off, "IHDR", &ihdr);

    // IDAT – datos sin comprimir (zlib raw + filter 0 por fila)
    // Para fase 0 usamos un zlib mínimo (stored blocks).
    const raw_size = (1 + width * 4) * height; // filter byte + RGBA
    var raw = try std.heap.page_allocator.alloc(u8, raw_size);
    defer std.heap.page_allocator.free(raw);

    var row: u32 = 0;
    var raw_off: usize = 0;
    while (row < height) : (row += 1) {
        raw[raw_off] = 0; // filter None
        raw_off += 1;
        const src_off = row * width * 4;
        @memcpy(raw[raw_off .. raw_off + width * 4], rgba[src_off .. src_off + width * 4]);
        raw_off += width * 4;
    }

    // zlib header + stored blocks (simplificado)
    // Zig 0.16: ArrayList se inicializa con `.empty` y lleva el allocator en
    // cada llamada (`appendSlice(allocator, ...)`) en vez de capturarlo.
    var zlib_buf: std.ArrayList(u8) = .empty;
    const page = std.heap.page_allocator;
    defer zlib_buf.deinit(page);
    try zlib_buf.appendSlice(page, &[_]u8{ 0x78, 0x01 }); // zlib header (no compression)

    // Un solo stored block
    const len: u16 = @intCast(raw_size);
    const nlen: u16 = ~len;
    try zlib_buf.append(page, 0x01); // BFINAL=1, BTYPE=00
    try zlib_buf.append(page, @truncate(len));
    try zlib_buf.append(page, @truncate(len >> 8));
    try zlib_buf.append(page, @truncate(nlen));
    try zlib_buf.append(page, @truncate(nlen >> 8));
    try zlib_buf.appendSlice(page, raw);

    // Adler32
    const adler = adler32(raw);
    var adler_bytes: [4]u8 = undefined;
    std.mem.writeInt(u32, &adler_bytes, adler, .big);
    try zlib_buf.appendSlice(page, &adler_bytes);

    try writeChunk(io, file, &off, "IDAT", zlib_buf.items);

    // IEND
    try writeChunk(io, file, &off, "IEND", &[_]u8{});
}

/// Escribe un chunk PNG. `offset` es la posicion acumulativa en el fichero:
/// en 0.16 `File.writeAll` desaparece y se escribe posicionalmente.
fn writeChunk(io: std.Io, file: std.Io.File, offset: *u64, ctype: *const [4]u8, data: []const u8) !void {
    var len_buf: [4]u8 = undefined;
    std.mem.writeInt(u32, &len_buf, @intCast(data.len), .big);
    try file.writePositionalAll(io, &len_buf, offset.*);
    offset.* += 4;
    try file.writePositionalAll(io, ctype, offset.*);
    offset.* += 4;
    try file.writePositionalAll(io, data, offset.*);
    offset.* += data.len;

    var crc = std.hash.crc.@"CRC-32/ISO-HDLC".init();
    crc.update(ctype);
    crc.update(data);
    var crc_buf: [4]u8 = undefined;
    std.mem.writeInt(u32, &crc_buf, crc.final(), .big);
    try file.writePositionalAll(io, &crc_buf, offset.*);
    offset.* += 4;
}

fn adler32(data: []const u8) u32 {
    var a: u32 = 1;
    var b: u32 = 0;
    for (data) |byte| {
        a = (a + byte) % 65521;
        b = (b + a) % 65521;
    }
    return (b << 16) | a;
}

/// API de alto nivel: genera y escribe los dos PNG.
pub fn generateAndWrite(io: std.Io, allocator: std.mem.Allocator, cfg: TextureConfig, out_dir: []const u8) !void {
    var result = try generate(allocator, cfg);
    defer result.deinit();

    try std.Io.Dir.cwd().createDirPath(io, out_dir);

    const albedo_path = try std.fmt.allocPrint(allocator, "{s}/albedo.png", .{out_dir});
    defer allocator.free(albedo_path);
    const normal_path = try std.fmt.allocPrint(allocator, "{s}/normal.png", .{out_dir});
    defer allocator.free(normal_path);

    try writePng(io, albedo_path, result.albedo, result.width, result.height);
    try writePng(io, normal_path, result.normal, result.width, result.height);
}
