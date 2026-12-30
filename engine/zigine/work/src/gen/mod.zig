//! MCP-Material – Material Content Pipeline (unificado con core Zigine)
//!
//! Fase 0.3: texturas + heightmap → mesh + trait OOP.
//!
//! Uso:
//!   const zigine = @import("zigine");
//!   var mesh = try zigine.gen.generateTerrainMesh(allocator, .{ .resolution = 64, .seed = 42 });

const std = @import("std");
const oop = @import("../core/oop.zig");

pub const texture = @import("texture/generator.zig");
pub const nodes = @import("texture/nodes.zig");
pub const fastnoise = @import("noise/fastnoise.zig");
pub const heightmap = @import("mesh/heightmap.zig");
pub const gltf = @import("export/gltf.zig");
pub const import = @import("import/zmesh.zig");
pub const joint_table = @import("import/joint_table.zig");

pub const TextureConfig = texture.TextureConfig;
pub const TextureResult = texture.TextureResult;
pub const NoiseParams = nodes.NoiseParams;
pub const HeightmapConfig = heightmap.HeightmapConfig;
pub const SkinnedVertex = import.SkinnedVertex;
pub const ImportedMesh = import.ImportedMesh;
pub const JointIndex = joint_table.JointIndex;
pub const NodeMap = joint_table.NodeMap;
pub const buildJointTable = joint_table.build;
pub const verifyJointBijection = joint_table.verifyBijection;

/// Contexto de generación pasado a cada nodo.
pub const GenerateContext = struct {
    /// Zig 0.16: la API de ficheros (`std.Io.Dir`) exige un `Io` explicito.
    /// Viaja en el contexto para que el trait GeneratorNode pueda escribir sin
    /// que cada funcion de exportacion lo repita como parametro suelto.
    io: std.Io,
    seed: u64 = 42,
    width: u32 = 256,
    height: u32 = 256,
    allocator: std.mem.Allocator,
    frequency: f32 = 0.02,
    octaves: u32 = 5,
    /// Para terreno: resolución del grid y escala.
    resolution: u32 = 64,
    size: f32 = 32.0,
    height_scale: f32 = 8.0,
    out_dir: ?[]const u8 = null,
};

/// Trait GeneratorNode – estilo OOP Java vía DefineTrait del core.
pub const GeneratorNodeTrait = oop.DefineTrait(struct {
    name: *const fn (*anyopaque) []const u8,
    generate: *const fn (*anyopaque, *GenerateContext) anyerror!void,
});

pub const GeneratorNode = GeneratorNodeTrait.Interface;

// ---------- Texture node ----------

pub const TextureGeneratorNode = struct {
    config: TextureConfig = .{},
    last_result: ?TextureResult = null,
    out_dir: ?[]const u8 = null,

    pub fn name(_: *TextureGeneratorNode) []const u8 {
        return "TextureGenerator (albedo+normal)";
    }

    pub fn generate(self: *TextureGeneratorNode, ctx: *GenerateContext) anyerror!void {
        self.config.width = ctx.width;
        self.config.height = ctx.height;
        self.config.seed = ctx.seed;
        self.config.frequency = ctx.frequency;
        self.config.octaves = ctx.octaves;

        if (self.last_result) |*r| r.deinit();
        self.last_result = try texture.generate(ctx.allocator, self.config);

        const dir = self.out_dir orelse ctx.out_dir;
        if (dir) |d| {
            try texture.generateAndWrite(ctx.io, ctx.allocator, self.config, d);
        }
    }

    pub fn deinit(self: *TextureGeneratorNode) void {
        if (self.last_result) |*r| r.deinit();
        self.last_result = null;
    }
};

pub const TextureGeneratorNodeImpl = oop.implStruct(GeneratorNodeTrait, TextureGeneratorNode);

pub fn toGeneratorNode(node: *TextureGeneratorNode) GeneratorNode {
    return TextureGeneratorNodeImpl.to_interface(node);
}

// ---------- Terrain (heightmap → mesh) node ----------

pub const TerrainGeneratorNode = struct {
    config: HeightmapConfig = .{},
    last_mesh: ?heightmap.Mesh = null,
    out_path: ?[]const u8 = null,

    pub fn name(_: *TerrainGeneratorNode) []const u8 {
        return "TerrainGenerator (heightmap→mesh)";
    }

    pub fn generate(self: *TerrainGeneratorNode, ctx: *GenerateContext) anyerror!void {
        self.config.resolution = ctx.resolution;
        self.config.size = ctx.size;
        self.config.height_scale = ctx.height_scale;
        self.config.seed = ctx.seed;
        self.config.frequency = ctx.frequency;
        self.config.octaves = ctx.octaves;

        if (self.last_mesh) |*m| m.deinit();
        self.last_mesh = try heightmap.generateTerrainMesh(ctx.allocator, self.config);

        if (self.out_path) |path| {
            if (self.last_mesh) |*m| {
                try heightmap.writeObj(ctx.io, path, m);
            }
        }
    }

    pub fn deinit(self: *TerrainGeneratorNode) void {
        if (self.last_mesh) |*m| m.deinit();
        self.last_mesh = null;
    }
};

pub const TerrainGeneratorNodeImpl = oop.implStruct(GeneratorNodeTrait, TerrainGeneratorNode);

pub fn toTerrainNode(node: *TerrainGeneratorNode) GeneratorNode {
    return TerrainGeneratorNodeImpl.to_interface(node);
}

// Referencia desde un bloque `comptime` (no desde `test`).
//
// Motivo: `zigine` se importa como modulo de dependencia desde tests/all_tests.zig, y los
// bloques `test` de los ficheros de un modulo importado no llegan a analizarse. Con solo
// `test { _ = @import(...) }` aqui, `zig build test` reportaba 23/23 (solo del engine) y los
// 7 tests del generador no se ejecutaban nunca. Un `comptime` si se evalua al analizar el
// fichero, asi que el test entra en el grafo y sus tests se recogen.
comptime {
    if (@import("builtin").is_test) _ = @import("texture/generator_test.zig");
}
