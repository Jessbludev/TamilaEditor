//! zigine-gen – Material Content Pipeline CLI
//!
//!   zig build gen -- texture --size 256 --seed 42 --out ./out/textures
//!   zig build gen -- terrain --res 64 --seed 42 --out ./out/terrain.glb
//!   zig build gen -- terrain --res 64 --format obj --out ./out/terrain.obj

const std = @import("std");
// Import por nombre: el modulo raiz es src/zigine.zig, que re-exporta gen/.
// Asi src/gen/ puede seguir importando ../core/ y ../../scene/ sin salirse del modulo.
const generator = @import("zigine").gen.texture;
const heightmap = @import("zigine").gen.heightmap;
const gltf = @import("zigine").gen.gltf;

pub fn main(init: std.process.Init) !void {
    // Zig 0.16: `main` recibe std.process.Init, que ya trae allocator, arena, io y args.
    // `init.io` es el parametro que exige la nueva API std.Io.Dir (0.16 movio
    // std.fs.Dir -> std.Io.Dir y todos sus metodos piden un `io` explicito).
    const allocator = init.arena.allocator();
    const io = init.io;

    const argv = try init.minimal.args.toSlice(init.arena.allocator());
    var idx: usize = 1; // argv[0] = ruta del ejecutable

    const sub = if (idx < argv.len) argv[idx] else {
        printUsage();
        return;
    };
    idx += 1;

    if (std.mem.eql(u8, sub, "texture")) {
        try cmdTexture(io, allocator, argv, &idx);
    } else if (std.mem.eql(u8, sub, "terrain")) {
        try cmdTerrain(io, allocator, argv, &idx);
    } else if (std.mem.eql(u8, sub, "help") or std.mem.eql(u8, sub, "--help")) {
        printUsage();
    } else {
        std.debug.print("Subcomando desconocido: {s}\n", .{sub});
        printUsage();
        std.process.exit(1);
    }
}

fn cmdTexture(io: std.Io, allocator: std.mem.Allocator, argv: []const [:0]const u8, idx: *usize) !void {
    var cfg = generator.TextureConfig{};
    var out_dir: []const u8 = "./out/textures";

    while (idx.* < argv.len) {
        const arg = argv[idx.*];
        idx.* += 1;
        if (std.mem.eql(u8, arg, "--size")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.width = try std.fmt.parseInt(u32, v, 10);
            cfg.height = cfg.width;
        } else if (std.mem.eql(u8, arg, "--width")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.width = try std.fmt.parseInt(u32, v, 10);
        } else if (std.mem.eql(u8, arg, "--height")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.height = try std.fmt.parseInt(u32, v, 10);
        } else if (std.mem.eql(u8, arg, "--seed")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.seed = try std.fmt.parseInt(u64, v, 10);
        } else if (std.mem.eql(u8, arg, "--freq")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.frequency = try std.fmt.parseFloat(f32, v);
        } else if (std.mem.eql(u8, arg, "--out")) {
            out_dir = nextArg(argv, idx) orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--strength")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.normal_strength = try std.fmt.parseFloat(f32, v);
        } else {
            std.debug.print("Argumento desconocido: {s}\n", .{arg});
            printUsage();
            std.process.exit(1);
        }
    }

    std.debug.print("Generando textura {d}x{d} seed={d} → {s}\n", .{ cfg.width, cfg.height, cfg.seed, out_dir });
    try generator.generateAndWrite(io, allocator, cfg, out_dir);
    std.debug.print("Listo: {s}/albedo.png + {s}/normal.png\n", .{ out_dir, out_dir });
}

fn cmdTerrain(io: std.Io, allocator: std.mem.Allocator, argv: []const [:0]const u8, idx: *usize) !void {
    var cfg = heightmap.HeightmapConfig{};
    var out_path: []const u8 = "./out/terrain.glb";
    var format: []const u8 = "glb"; // glb | gltf | obj
    var albedo_uri: ?[]const u8 = null;
    var normal_uri: ?[]const u8 = null;

    while (idx.* < argv.len) {
        const arg = argv[idx.*];
        idx.* += 1;
        if (std.mem.eql(u8, arg, "--res") or std.mem.eql(u8, arg, "--resolution")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.resolution = try std.fmt.parseInt(u32, v, 10);
        } else if (std.mem.eql(u8, arg, "--size")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.size = try std.fmt.parseFloat(f32, v);
        } else if (std.mem.eql(u8, arg, "--height-scale")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.height_scale = try std.fmt.parseFloat(f32, v);
        } else if (std.mem.eql(u8, arg, "--seed")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.seed = try std.fmt.parseInt(u64, v, 10);
        } else if (std.mem.eql(u8, arg, "--freq")) {
            const v = nextArg(argv, idx) orelse return error.MissingValue;
            cfg.frequency = try std.fmt.parseFloat(f32, v);
        } else if (std.mem.eql(u8, arg, "--out")) {
            out_path = nextArg(argv, idx) orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--format")) {
            format = nextArg(argv, idx) orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--albedo")) {
            albedo_uri = nextArg(argv, idx) orelse return error.MissingValue;
        } else if (std.mem.eql(u8, arg, "--normal")) {
            normal_uri = nextArg(argv, idx) orelse return error.MissingValue;
        } else {
            std.debug.print("Argumento desconocido: {s}\n", .{arg});
            printUsage();
            std.process.exit(1);
        }
    }

    // Infer format from extension if default
    if (std.mem.endsWith(u8, out_path, ".obj")) format = "obj";
    if (std.mem.endsWith(u8, out_path, ".gltf")) format = "gltf";
    if (std.mem.endsWith(u8, out_path, ".glb")) format = "glb";

    std.debug.print("Generando terreno res={d} size={d:.1} seed={d} format={s} → {s}\n", .{ cfg.resolution, cfg.size, cfg.seed, format, out_path });
    var mesh = try heightmap.generateTerrainMesh(allocator, cfg);
    defer mesh.deinit();

    // Asegura el directorio de destino antes de exportar.
    if (std.fs.path.dirname(out_path)) |dir| {
        if (dir.len > 0) try std.Io.Dir.cwd().createDirPath(io, dir);
    }

    if (std.mem.eql(u8, format, "obj")) {
        try heightmap.writeObj(io, out_path, &mesh);
    } else if (std.mem.eql(u8, format, "gltf")) {
        try gltf.writeGltf(io, out_path, &mesh, .{
            .mesh_name = "terrain",
            .albedo_uri = albedo_uri,
            .normal_uri = normal_uri,
        });
    } else {
        try gltf.writeGlb(io, out_path, &mesh, .{
            .mesh_name = "terrain",
            .albedo_uri = albedo_uri,
            .normal_uri = normal_uri,
        });
    }

    std.debug.print("Listo: {s} ({d} verts, {d} indices)\n", .{ out_path, mesh.vertices.len, mesh.indices.len });
}

/// Siguiente flag, o null si se acabaron los argumentos.
fn nextArg(argv: []const [:0]const u8, idx: *usize) ?[:0]const u8 {
    if (idx.* >= argv.len) return null;
    defer idx.* += 1;
    return argv[idx.*];
}

fn printUsage() void {
    std.debug.print(
        \\zigine-gen – Material Content Pipeline CLI
        \\
        \\  zig build gen -- texture [opciones]
        \\  zig build gen -- terrain [opciones]
        \\
        \\texture:
        \\  --size N / --seed N / --freq F / --out DIR
        \\
        \\terrain:
        \\  --res N            Resolución del grid (default 64)
        \\  --size F           Ancho del terreno (default 32)
        \\  --height-scale F   Escala vertical (default 8)
        \\  --seed N / --freq F
        \\  --format glb|gltf|obj   (default glb; también se infiere por extensión)
        \\  --out PATH         (default ./out/terrain.glb)
        \\  --albedo URI       Textura albedo relativa (opcional, glTF)
        \\  --normal URI       Normal map relativa (opcional, glTF)
        \\
        \\Ejemplos:
        \\  zig build gen -- terrain --res 128 --seed 7 --out ./out/t.glb
        \\  zig build gen -- terrain --res 64 --format obj --out ./out/t.obj
        \\  zig build gen -- terrain --res 64 --albedo albedo.png --out ./out/t.gltf
        \\
    , .{});
}
