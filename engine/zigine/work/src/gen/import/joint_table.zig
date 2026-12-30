//! Union de los skins de un glTF en una sola tabla de joints.
//!
//! Este es el punto mas delicado del importador y el unico cuyo fallo NO da
//! crash: un joint renumerado mal produce una figura deformada, no un error.
//! Por eso la tabla se construye en orden de skin y de joint (identidad estable, no
//! dependiente de un hash) y por eso hay un test que comprueba la biyeccion.

const std = @import("std");
const zmesh = @import("zmesh.zig");

pub const JointIndex = u16;

pub const Error = error{
    /// Un skin referencia un nodo que no existe en la lista de nodos.
    JointNodeOutOfRange,
    /// La jerarquia de nodos tiene un ciclo: no se puede linearizar.
    NodeCycle,
    /// El modelo declara mas joints de los que caben en u16.
    TooManyJoints,
};

/// Indice de un nodo del glTF -> indice global en la tabla de joints.
/// `null` = ese nodo no es un joint (no lo nombra ningun skin).
pub const NodeMap = struct {
    allocator: std.mem.Allocator,
    /// node_index -> global joint index, o null si no es joint.
    to_joint: []?JointIndex,
    /// global joint index -> node_index del glTF original (para el test).
    ///
    /// Ojo: se guarda el slice TAL CUAL se reservo, sin recortar a `count`.
    /// Liberar un slice mas corto que la reserva original lanza
    /// "Invalid free" con el allocator de debug. Los joints validos son los
    /// primeros `count`; el resto se deja a cero.
    to_node: []u32,
    count: usize = 0,

    pub fn deinit(self: *NodeMap) void {
        self.allocator.free(self.to_joint);
        self.allocator.free(self.to_node);
    }

    pub fn get(self: *const NodeMap, node_index: u32) ?JointIndex {
        if (node_index >= self.to_joint.len) return null;
        return self.to_joint[node_index];
    }
};

/// Construye la union de los joints de todos los skins.
///
/// `skins[i].joints` son indices de nodo. Se recorren en orden de skin y, dentro
/// de cada skin, en orden de joint, de modo que dos exportaciones del mismo
/// asset dan la misma tabla.
///
/// Guarda tambien `parent` de cada joint para que el runtime pueda animar.
pub fn build(
    allocator: std.mem.Allocator,
    node_count: u32,
    skins: []const []const u32,
    parent_of_node: []const i32,
) !struct { map: NodeMap, parents: []i32 } {
    if (node_count == 0) return error.OutOfMemory;

    const to_joint = try allocator.alloc(?JointIndex, node_count);
    errdefer allocator.free(to_joint);
    @memset(to_joint, null);

    // Primera pasada: contar para reservar exactamente una vez.
    var count: usize = 0;
    for (skins) |s| count += s.len;
    if (count > std.math.maxInt(JointIndex)) return Error.TooManyJoints;

    const to_node = try allocator.alloc(u32, count);
    errdefer allocator.free(to_node);
    // count es una cota superior: con joints repetidos entre skins, n < count.
    // Los huecos de n..count se dejan a cero, no sin inicializar: comparar o
    // iterar el slice entero no debe leer basura (un test lo hizo y fallo por
    // exactamente eso).
    @memset(to_node, 0);

    // Segunda pasada: asignar. Determinista porque el orden de skin y de joint
    // es el del fichero, no el de un hash.
    var n: usize = 0;
    for (skins) |s| {
        for (s) |node| {
            if (node >= node_count) return Error.JointNodeOutOfRange;
            if (to_joint[node] == null) {
                to_joint[node] = @intCast(n);
                to_node[n] = node;
                n += 1;
            }
        }
    }

    // Traducir padre de nodo a padre de joint.
    const parents = try allocator.alloc(i32, n);
    errdefer allocator.free(parents);
    for (parents, 0..) |*p, gi| {
        const node = to_node[gi];
        const parent_node = parent_of_node[node];
        p.* = if (parent_node < 0)
            zmesh.NO_PARENT
        else if (to_joint[@intCast(parent_node)]) |pj|
            @intCast(pj)
        else
            // El padre existe pero no es joint: esta malla no lo necesita, pero
            // el runtime espera una raiz. Se marca como raiz.
            zmesh.NO_PARENT;
    }

    return .{
        .map = .{
            .allocator = allocator,
            .to_joint = to_joint,
            .to_node = to_node,
            .count = n,
        },
        .parents = parents,
    };
}

/// Renumera los JOINTS_0 de una primitiva segun la tabla global.
///
/// `in` son indices de *joint dentro de su skin*; `skin_joints` son los nodos
/// de ese skin, en el mismo orden. Se traduce en dos pasos: joint local -> nodo
/// -> joint global. Omitir el paso intermedio es exactamente el bug que deforma
/// la figura sin fallar.
pub fn remapPrimitive(
    map: *const NodeMap,
    skin_joints: []const u32,
    in: []const u16,
    out: []u16,
) !void {
    if (in.len != out.len) return error.OutOfMemory;
    for (in, 0..) |local, i| {
        if (local >= skin_joints.len) return zmesh.ImportError.JointOutOfRange;
        const global = map.get(skin_joints[local]) orelse
            return zmesh.ImportError.JointOutOfRange;
        out[i] = global;
    }
}

/// Test de la biyeccion, que es el invariante que de verdad importa.
///
/// Si esto pasa, un joint renumerado mal es practicamente imposible: para cada
/// skin y cada joint local, el nombre del nodo global tiene que coincidir con el
/// del joint local original. Un bug de off-by-one o de reordenacion rompe aqui
/// aunque la figura "parezca" casi correcta.
pub fn verifyBijection(
    map: *const NodeMap,
    node_name: anytype,
    skins: []const []const u32,
) !void {
    for (skins, 0..) |skin_joints, si| {
        _ = si;
        for (skin_joints) |node| {
            const global = map.get(node) orelse return zmesh.ImportError.JointOutOfRange;
            const g_node = map.to_node[global];
            // Mismo nombre de nodo por los dos lados. Se comparan los slices
            // directamente: tomar & de un temporal no compila.
            const g_name = node_name(g_node);
            const l_name = node_name(node);
            if (!std.mem.eql(u8, g_name, l_name)) return error.BijectionBroken;
        }
    }
}
