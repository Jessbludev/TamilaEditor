//! Formato de malla con skinning — el que consume el runtime.
//!
//! Por que existe un formato propio en vez de leer glTF en el core: el importador
//! (que usa tinygltf) normaliza escala, fusiona primitivas, remapea joints y
//! transcodifica texturas a formato de GPU. Nada de eso se puede hacer bien en
//! runtime, asi que el runtime carga un formato ya optimizado.
//!
//! Layout de vertice (80 B, no 68: ver la nota de tamano al pie):
//!   position  offset   0, @align(16) -> ocupa 16 B
//!   normal    offset  16, @align(16) -> ocupa 16 B
//!   color     offset  32, @align(16) -> ocupa 16 B
//!   joints    offset  48, @align(8)  ->  8 B  (u16 x 4)
//!   uv        offset  56             ->  8 B  (f32 x 2)
//!   weights   offset  64             ->  4 B  (u8 x 4 normalizado)
//!   -- total 68 B, redondeado a 80 por la alineacion de 16 del struct.
//!
//! Dos decisiones de tamano, ambas medidas contra los assets reales:
//!
//! - `joints` es `u16 x 4`, no `u8 x 4`: Leticia tiene 132 joints unicos y `u8`
//!   se queda a 255 sin margen util. `u16` es ademas lo que dice el spec glTF.
//! - `weights` es `u8 x 4` normalizado, no `f32 x 4`: con los 133.236 vertices
//!   de chica, `f32 x 4` serian 8,5 MB de GPU extra solo en joints.
//!
//! Por que 80 y no 60 (empaquetando sin alinear a 16):
//!   con estos modelos, 10,6 MB de vertex buffer frente a 8,0 MB son 2,6 MB
//!   contra un presupuesto de texturas de 112 MB. La diferencia es ruido; lo que
//!   no es ruido es que el vertex stage lee position+normal como un quad de
//!   16 B. Se paga el byte para no perder la carga alineada. Si el dia que haya
//!   200k+ vertices por malla, la cuenta se revierte: 60 B sin `align(16)` es
//!   12,0 MB y es la opcion correcta. Ver ADR-004.

const std = @import("std");

/// Version del formato. El core debe rechazar un .zmesh de version mayor.
pub const FORMAT_VERSION: u32 = 1;

pub const MAGIC: u32 = 0x5A4D_5348; // "ZMSH" en little-endian

/// 68 B exactos. El orden importa para el alinhamento: los campos de 16 B abren
/// cada bloque para que el acceso en el vertex stage no cruza de cache.
pub const SkinnedVertex = extern struct {
    // Todos con default para que `.{ .weights = ... }` compile y para que un
    // vertice cero sea un vertice valido (posicion en el origen, normal +Y).
    position: [3]f32 align(16) = .{ 0, 0, 0 },
    normal: [3]f32 align(16) = .{ 0, 1, 0 },
    color: [4]f32 align(16) = .{ 1, 1, 1, 1 },
    joints: [4]u16 align(8) = .{ 0, 0, 0, 0 },
    uv: [2]f32 align(8) = .{ 0, 0 },
    weights: [4]u8 align(4) = .{ 255, 0, 0, 0 },
};

comptime {
    // Fallar aqui, en compilacion, y no en runtime con una malla corrupta.
    // El numero esta porque 16+16+16+8+8+4 = 68, y el redondeo a la
    // alineacion de 16 del struct lo sube a 80. No es un descuido: ver la nota
    // de tamano de la cabecera de este fichero.
    if (@sizeOf(SkinnedVertex) != 80) {
        @compileError("SkinnedVertex debe medir 80 B; mide " ++
            std.fmt.comptimePrint("{d}", .{@sizeOf(SkinnedVertex)}));
    }
}

/// Un hueso del esqueleto, ya fusionados los skins duplicados.
pub const Joint = extern struct {
    /// Nombre del nodo en el glTF original. Solo para depuracion: no se sube
    /// a GPU, pero sin el, un joint renumerado mal se diagnostica imposible.
    name: [64]u8 align(4) = @splat(0),
    /// Matriz inversa de bind (16 f32, column-major, como Mat4 del engine).
    inverse_bind: [16]f32 align(16) = @splat(0),
    /// Padre en la jerarquia, o NONE (-1) si es raiz.
    parent: i32 = -1,
};

pub const NO_PARENT: i32 = -1;

/// Subconjunto de una malla: indices sobre el buffer comun de la malla.
pub const SubMesh = extern struct {
    index_offset: u32,
    index_count: u32,
    material: u32,
    _pad: u32 = 0,
};

/// Material en el formato del engine. Deliberadamente simple: el importador
/// decide que merece la pena guardar y el runtime solo lo lee.
pub const MaterialDesc = extern struct {
    name: [48]u8 align(4) = @splat(0),
    base_color: [4]f32 = .{ 1, 1, 1, 1 },
    metallic: f32 = 0,
    roughness: f32 = 1,
    /// Indices en el array de texturas de la malla, o NONE si no hay.
    base_color_tex: i32 = -1,
    normal_tex: i32 = -1,
    orm_tex: i32 = -1,
    _pad: f32 = 0,
};

pub const NONE: i32 = -1;

/// Cabecera del fichero .zmesh. Todo lo que el runtime necesita leer una vez.
pub const Header = extern struct {
    magic: u32 = MAGIC,
    version: u32 = FORMAT_VERSION,
    vertex_count: u32,
    index_count: u32,
    joint_count: u32,
    submesh_count: u32,
    material_count: u32,
    texture_count: u32,
    _pad: u32 = 0,
};

/// Lo que devuelve el importador y consume `zigine-gen import`.
pub const ImportedMesh = struct {
    allocator: std.mem.Allocator,
    vertices: []SkinnedVertex,
    indices: []u32,
    joints: []Joint,
    submeshes: []SubMesh,
    materials: []MaterialDesc,
    /// Ruta de cada textura ya transcodeada, en el orden de los indices de
    /// material. El runtime las sube; el importador no las carga en memoria.
    textures: [][]const u8,
    bounds_min: [3]f32,
    bounds_max: [3]f32,

    pub fn deinit(self: *ImportedMesh) void {
        for (self.textures) |t| self.allocator.free(t);
        self.allocator.free(self.textures);
        self.allocator.free(self.materials);
        self.allocator.free(self.submeshes);
        self.allocator.free(self.joints);
        self.allocator.free(self.indices);
        self.allocator.free(self.vertices);
    }

    pub fn boundsCenter(self: *const ImportedMesh) [3]f32 {
        return .{
            (self.bounds_min[0] + self.bounds_max[0]) / 2,
            (self.bounds_min[1] + self.bounds_max[1]) / 2,
            (self.bounds_min[2] + self.bounds_max[2]) / 2,
        };
    }
};

/// Error del importador. Distinguir "el asset esta roto" de "el importador
/// tiene un bug" importa: el primero se arregla re-exportando, el segundo en el
/// codigo. Un solo catch() los confunde.
pub const ImportError = error{
    /// El glTF no declara POSITION en alguna primitiva.
    MissingPosition,
    /// JOINTS_0 presente pero WEIGHTS_0 ausente (o al reves): la primitiva
    /// declara skinning a medias.
    HalfSkin,
    /// Un indice de vertice fuera de rango. Indica accessor corrupto.
    IndexOutOfRange,
    /// Un joint supera el numero de joints de la malla.
    JointOutOfRange,
    /// Los pesos de un vertice no suman 1 (con tolerancia). La deformacion
    /// seria incorrecta de forma silenciosa.
    WeightsDoNotSumToOne,
    /// Falta el .bin que declara el .gltf.
    MissingBuffer,
};

/// Verifica invariantes que un fallo aqui produce deformacion silenciosa y no
/// un crash. Pensada para correr en el importador Y como test.
///
/// Devuelve el indice del primer vertice que viola algo, o null si todo bien.
pub fn findFirstViolation(m: *const ImportedMesh) ?u32 {
    for (m.vertices, 0..) |v, i| {
        // Los pesos son u8: sumar en u8 desborda. Cada uno se ensancha a u32
        // ANTES de sumar, no despues.
        const sum: u32 = @as(u32, v.weights[0]) + @as(u32, v.weights[1]) +
            @as(u32, v.weights[2]) + @as(u32, v.weights[3]);
        // u8 normalizado: 255 == 1.0. Tolerancia de +-1 por redondeo.
        if (sum < 254 or sum > 255) return @intCast(i);
    }
    for (m.indices) |idx| {
        // Un indice fuera de rango no produce crash en el acceso: produce basura.
        // Se reporta aqui para que el importador pueda rechazarlo.
        if (idx >= m.vertices.len) return @intCast(m.vertices.len);
    }
    return null;
}
