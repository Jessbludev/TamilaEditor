// shaderforge.zig — panel nativo ShaderForge + compilador de fondo.
//
// BIG O por frame:
//   Dibujar panel          : O(Nv), Nv = nodos visibles; N ≤ 64.
//   Sondeo del compilador  : O(1), tryLock; nunca espera al worker.
//   Compilar snapshot      : O(N+E+S), worker dedicado; E ≤ 192, S = GLSL emitido.
//   Guardar grafo/GLSL     : O(N+E+S), operación explícita de archivo, fuera de frame loop.
// Memoria: arrays fijos y un snapshot por solicitud; no se generan logs/telemetría.
const std = @import("std");
const c = @import("c");
const shading = @import("shading");

const code_capacity = 16 * 1024;
const json_capacity = 8 * 1024;
const State = enum { idle, queued, compiling, ready, failed };

/// Worker único; mantiene lock sólo al copiar el snapshot/publicar el resultado.
/// UI consulta con tryLock: la compilación nunca ejecuta en el hilo de render.
const Compiler = struct {
    mutex: std.Io.Mutex = .init,
    wake: std.Io.Condition = .init,
    thread: ?std.Thread = null,
    stop: bool = false,
    pending: bool = false,
    result_pending: bool = false,
    result_ok: bool = false,
    state: State = .idle,
    snapshot: shading.Graph = .{},
    output: [code_capacity]u8 = undefined,
    output_len: usize = 0,
    revision: u64 = 0,
    output_revision: u64 = 0,

    /// O(1) — crea un único trabajador de compilación para la vida del panel.
    fn init(self: *Compiler, io: std.Io) !void {
        self.thread = try std.Thread.spawn(.{}, run, .{ self, io });
    }

    /// O(1) + join del worker al cerrar el editor; nunca ocurre durante un frame.
    fn deinit(self: *Compiler, io: std.Io) void {
        self.mutex.lockUncancelable(io);
        self.stop = true;
        self.wake.signal(io);
        self.mutex.unlock(io);
        if (self.thread) |thread| thread.join();
    }

    /// O(1), copia snapshot fijo; tryLock evita esperar en la UI.
    fn submit(self: *Compiler, graph: *const shading.Graph, revision: u64, io: std.Io) bool {
        if (!self.mutex.tryLock()) return false;
        defer self.mutex.unlock(io);
        if (self.stop or self.pending or self.state == .compiling) return false;
        self.snapshot = graph.*;
        self.revision = revision;
        self.pending = true;
        self.state = .queued;
        self.result_pending = false;
        self.wake.signal(io);
        return true;
    }

    /// O(S) una sola vez por resultado; lock omitido si worker tiene sección crítica.
    fn takeResult(self: *Compiler, destination: *[code_capacity + 1]u8, len: *usize, revision: *u64, io: std.Io) ?bool {
        if (!self.mutex.tryLock()) return null;
        defer self.mutex.unlock(io);
        if (!self.result_pending) return null;
        len.* = self.output_len;
        revision.* = self.output_revision;
        @memcpy(destination[0..self.output_len], self.output[0..self.output_len]);
        self.result_pending = false;
        return self.result_ok;
    }

    /// O(1); si el worker tiene el lock, conserva estado anterior sin bloquear.
    fn currentState(self: *Compiler, cached: State, io: std.Io) State {
        if (!self.mutex.tryLock()) return cached;
        defer self.mutex.unlock(io);
        return self.state;
    }

    /// O(N+E+S) en hilo trabajador, sin I/O, logs ni llamadas a UI.
    fn run(self: *Compiler, io: std.Io) void {
        while (true) {
            self.mutex.lockUncancelable(io);
            while (!self.stop and !self.pending) self.wake.waitUncancelable(io, &self.mutex);
            if (self.stop) {
                self.mutex.unlock(io);
                return;
            }
            const graph = self.snapshot;
            const revision = self.revision;
            self.pending = false;
            self.state = .compiling;
            self.mutex.unlock(io);

            var local: [code_capacity]u8 = undefined;
            var writer: std.Io.Writer = .fixed(&local);
            const generated = graph.generate(&writer);

            self.mutex.lockUncancelable(io);
            self.output_revision = revision;
            if (generated) |_| {
                const bytes = writer.buffered();
                @memcpy(self.output[0..bytes.len], bytes);
                self.output_len = bytes.len;
                self.result_pending = true;
                self.result_ok = true;
                self.state = .ready;
            } else |_| {
                self.output_len = 0;
                self.result_pending = true;
                self.result_ok = false;
                self.state = .failed;
            }
            self.wake.signal(io);
            self.mutex.unlock(io);
        }
    }
};

pub const Panel = struct {
    graph: shading.Graph = .{},
    selected: u8 = 5,
    graph_revision: u64 = 1,
    wire_source: ?u8 = null,
    compiler: Compiler = .{},
    compiler_state: State = .idle,
    source: [code_capacity + 1]u8 = @splat(0),
    source_len: usize = 0,
    source_valid: bool = false,
    export_path: [256]u8 = pathBuffer("active.frag"),
    graph_path: [256]u8 = pathBuffer("active.json"),
    message: [256]u8 = pathBuffer("Listo. Compila para validar el grafo."),

    /// O(1): inicia worker y snapshot inicial del material PBR.
    pub fn init(self: *Panel, io: std.Io) !void {
        self.graph = shading.demo();
        self.selected = 5;
        try self.compiler.init(io);
    }

    /// O(1) + join al salir, fuera del bucle de frame.
    pub fn deinit(self: *Panel, io: std.Io) void {
        self.compiler.deinit(io);
    }

    /// O(Nv) para dibujar, con N ≤ 64; ninguna generación GLSL sucede aquí.
    pub fn draw(self: *Panel, ui: ?*c.TamilaUi, io: std.Io) void {
        if (self.compiler_state == .idle and self.source_len == 0) {
            if (self.compiler.submit(&self.graph, self.graph_revision, io)) self.compiler_state = .queued;
        }
        var result_revision: u64 = 0;
        if (self.compiler.takeResult(&self.source, &self.source_len, &result_revision, io)) |compiled| {
            self.source_valid = compiled and result_revision == self.graph_revision;
            if (result_revision != self.graph_revision) {
                self.setMessage("Resultado obsoleto descartado; vuelve a compilar el grafo editado.");
            } else {
                self.setMessage(if (self.source_valid) "Compilación GLSL 450 lista." else "Error: grafo cíclico, inválido o sin salida.");
            }
        }
        self.compiler_state = self.compiler.currentState(self.compiler_state, io);

        const open = c.tamila_ui_begin(ui, "ShaderForge · Editor de materiales", 0);
        defer c.tamila_ui_end(ui);
        if (!open) return;

        c.tamila_ui_text(ui, "SHADERFORGE   /   MATERIAL PBR");
        c.tamila_ui_same_line(ui);
        c.tamila_ui_text(ui, "Vulkan · GLSL 450 · grafo nativo");
        c.tamila_ui_separator(ui);

        c.tamila_ui_text(ui, "BIBLIOTECA DE NODOS");
        const add_kinds = [_]shading.NodeType{ .color, .normal, .light_dir, .float, .time, .add, .mul, .mix, .dot, .normalize, .sine, .noise, .fresnel, .ggx_d, .smith_g };
        const labels = [_][*:0]const u8{ "+ Color", "+ Normal", "+ Luz", "+ Float", "+ Tiempo", "+ Suma", "+ Producto", "+ Mix", "+ Dot", "+ Normalize", "+ Seno", "+ Noise", "+ Fresnel", "+ GGX", "+ Smith" };
        for (add_kinds, labels, 0..) |kind, label, i| {
            if (c.tamila_ui_button(ui, label)) self.addNode(kind);
            if (i % 5 != 4) c.tamila_ui_same_line(ui);
        }
        c.tamila_ui_separator(ui);

        c.tamila_ui_text(ui, "GRAFO DE MATERIALES");
        c.tamila_ui_same_line(ui);
        c.tamila_ui_text_int(ui, "Nodos", @intCast(self.graph.len));
        for (self.graph.nodes[0..self.graph.len], 0..) |node, i| {
            var label_buf: [80]u8 = undefined;
            const label = std.fmt.bufPrintSentinel(&label_buf, "{s}   ·   {s}##sf_node_{d}", .{ nodeLabel(node.kind), @tagName(node.kind), i }, 0) catch unreachable;
            if (c.tamila_ui_selectable(ui, label, self.selected == i)) self.selected = @intCast(i);
            if (connectedSlots(node) > 0) {
                var edge_buf: [96]u8 = undefined;
                const edge_text = std.fmt.bufPrintSentinel(&edge_buf, "       Entradas conectadas: {d}", .{connectedSlots(node)}, 0) catch unreachable;
                c.tamila_ui_text(ui, edge_text);
            }
        }

        c.tamila_ui_separator(ui);
        c.tamila_ui_text(ui, "INSPECTOR DE NODO");
        self.drawInspector(ui);
        if (c.tamila_ui_button(ui, "Marcar selección como origen")) {
            if (self.selected < self.graph.len and self.graph.nodes[self.selected].kind != .output) {
                self.wire_source = self.selected;
                self.setMessage("Origen armado; selecciona destino y puerto.");
            } else {
                self.setMessage("Output no puede usarse como origen.");
            }
        }
        c.tamila_ui_same_line(ui);
        if (c.tamila_ui_button(ui, "Conectar al slot 0")) self.connectSlot(0);
        c.tamila_ui_same_line(ui);
        if (c.tamila_ui_button(ui, "Slot 1")) self.connectSlot(1);
        c.tamila_ui_same_line(ui);
        if (c.tamila_ui_button(ui, "Slot 2")) self.connectSlot(2);
        if (c.tamila_ui_button(ui, "Conectar selección -> salida")) self.connectSelected();
        c.tamila_ui_same_line(ui);
        if (c.tamila_ui_button(ui, "Eliminar nodo")) self.removeSelected();
        c.tamila_ui_same_line(ui);
        if (c.tamila_ui_button(ui, "Restaurar ejemplo PBR")) self.restoreDemo();

        c.tamila_ui_separator(ui);
        if (c.tamila_ui_button(ui, "Compilar GLSL 450")) {
            if (self.compiler.submit(&self.graph, self.graph_revision, io)) {
                self.compiler_state = .queued;
                self.source_valid = false;
                self.setMessage("Compilación en segundo plano…");
            } else {
                self.setMessage("Worker ocupado; inténtalo de nuevo en un momento.");
            }
        }
        c.tamila_ui_same_line(ui);
        if (c.tamila_ui_button(ui, "Guardar grafo JSON")) self.saveJson(io);
        c.tamila_ui_same_line(ui);
        if (c.tamila_ui_button(ui, "Exportar shader")) self.saveShader(io);

        _ = c.tamila_ui_input_text(ui, "Ruta shader", self.export_path[0..].ptr, @intCast(self.export_path.len));
        _ = c.tamila_ui_input_text(ui, "Ruta grafo", self.graph_path[0..].ptr, @intCast(self.graph_path.len));
        const message_len = std.mem.indexOfScalar(u8, self.message[0..], 0) orelse self.message.len;
        c.tamila_ui_text(ui, self.message[0..message_len :0].ptr);
        c.tamila_ui_text(ui, switch (self.compiler_state) {
            .idle => "Estado: sin compilar",
            .queued => "Estado: en cola",
            .compiling => "Estado: compilando fuera del hilo de UI",
            .ready => "Estado: GLSL generado",
            .failed => "Estado: validación fallida",
        });

        c.tamila_ui_separator(ui);
        c.tamila_ui_text(ui, "VISTA PREVIA GLSL · SÓLO LECTURA");
        if (self.source_valid and self.source_len > 0) {
            self.source[self.source_len] = 0;
            c.tamila_ui_text(ui, self.source[0..self.source_len :0].ptr);
        } else {
            c.tamila_ui_text(ui, "Pulsa Compilar GLSL 450 para validar y generar el fragment shader.");
        }
    }

    /// O(1): alta en capacidad fija y selección directa.
    fn addNode(self: *Panel, kind: shading.NodeType) void {
        const id = self.graph.add(.{ .kind = kind }) catch {
            self.setMessage("Capacidad alcanzada: máximo 64 nodos.");
            return;
        };
        self.selected = id;
        self.touchGraph();
        self.setMessage("Nodo añadido. Ajusta propiedades y conecta al output.");
    }

    /// O(N): localiza salida y conecta un slot fijo; validación completa al compilar.
    fn connectSelected(self: *Panel) void {
        if (self.selected >= self.graph.len or self.graph.nodes[self.selected].kind == .output) {
            self.setMessage("Selecciona un nodo distinto de Output.");
            return;
        }
        for (self.graph.nodes[0..self.graph.len], 0..) |node, i| {
            if (node.kind == .output) {
                self.graph.connect(self.selected, @intCast(i), 0) catch {
                    self.setMessage("No se pudo conectar el nodo al output.");
                    return;
                };
                self.touchGraph();
                self.setMessage("Conexión aplicada al slot de salida.");
                return;
            }
        }
        self.setMessage("El grafo no contiene nodo Output.");
    }

    /// O(1): aplica conexión a uno de los tres puertos fijos; valida ciclos al compilar.
    fn connectSlot(self: *Panel, slot: u8) void {
        const source = self.wire_source orelse {
            self.setMessage("Marca primero un nodo origen.");
            return;
        };
        if (self.selected >= self.graph.len or source >= self.graph.len) {
            self.wire_source = null;
            self.setMessage("Origen o destino ya no existe.");
            return;
        }
        self.graph.connect(source, self.selected, slot) catch {
            self.setMessage("Puerto inválido para el nodo destino.");
            return;
        };
        self.wire_source = null;
        self.touchGraph();
        self.setMessage("Enlace aplicado; compila para validar ciclos.");
    }

    /// O(N·slots), N ≤ 64; limpia referencias y remapea índices antes de compactar.
    fn removeSelected(self: *Panel) void {
        if (self.selected >= self.graph.len or self.graph.nodes[self.selected].kind == .output) {
            self.setMessage("El nodo Output no puede eliminarse.");
            return;
        }
        const removed = self.selected;
        for (self.graph.nodes[0..self.graph.len]) |*node| {
            for (&node.in) |*source| if (source.*) |id| {
                if (id == removed) {
                    source.* = null;
                } else if (id > removed) {
                    source.* = id - 1;
                }
            };
        }
        var i: usize = removed;
        while (i + 1 < self.graph.len) : (i += 1) self.graph.nodes[i] = self.graph.nodes[i + 1];
        self.graph.len -= 1;
        self.selected = @min(removed, self.graph.len - 1);
        self.touchGraph();
        self.setMessage("Nodo eliminado; enlaces huérfanos desconectados.");
    }

    /// O(1): restaura un pequeño grafo PBR de ejemplo sin reindexado externo.
    fn restoreDemo(self: *Panel) void {
        self.graph = shading.demo();
        self.selected = 5;
        self.touchGraph();
        self.setMessage("Grafo PBR de ejemplo restaurado.");
    }

    /// O(1): controles fijos del tipo de nodo seleccionado.
    fn drawInspector(self: *Panel, ui: ?*c.TamilaUi) void {
        if (self.selected >= self.graph.len) return;
        var node = &self.graph.nodes[self.selected];
        var label_buf: [64]u8 = undefined;
        const selected_label = std.fmt.bufPrintSentinel(&label_buf, "#{d} · {s}", .{ self.selected, nodeLabel(node.kind) }, 0) catch unreachable;
        c.tamila_ui_text(ui, selected_label);
        var modified = false;
        switch (node.kind) {
            .float => modified = c.tamila_ui_slider_float(ui, "Valor", &node.value[0], -10, 10),
            .color, .vec3 => {
                modified = c.tamila_ui_slider_float(ui, "Rojo / X", &node.value[0], 0, 1) or modified;
                modified = c.tamila_ui_slider_float(ui, "Verde / Y", &node.value[1], 0, 1) or modified;
                modified = c.tamila_ui_slider_float(ui, "Azul / Z", &node.value[2], 0, 1) or modified;
            },
            .ggx_d, .smith_g, .fresnel => {
                modified = c.tamila_ui_slider_float(ui, "Parámetro A", &node.value[0], 0, 1) or modified;
                modified = c.tamila_ui_slider_float(ui, "Rugosidad", &node.value[1], 0.02, 1) or modified;
            },
            else => c.tamila_ui_text(ui, "Este nodo no expone parámetros editables."),
        }
        if (modified) self.touchGraph();
    }

    /// O(N+E+S): serializa estructura compatible con ShaderForge v1 en un buffer fijo.
    fn saveJson(self: *Panel, io: std.Io) void {
        var storage: [json_capacity]u8 = undefined;
        var w: std.Io.Writer = .fixed(&storage);
        w.writeAll("{\n  \"version\":1,\n  \"name\":\"Tamila PBR\",\n  \"nodes\":[\n") catch {
            self.setMessage("No se pudo serializar el grafo JSON.");
            return;
        };
        for (self.graph.nodes[0..self.graph.len], 0..) |node, i| {
            w.print("    {{\"id\":{d},\"type\":\"{s}\",\"pos\":[{d},{d}],\"a\":{d:.6},\"b\":{d:.6},\"value\":[{d:.6},{d:.6},{d:.6}]}}{s}\n", .{ i, jsonNodeType(node.kind), 100 + @as(i64, @intCast(i % 4)) * 190, 80 + @as(i64, @intCast(i / 4)) * 88, node.value[0], node.value[1], node.value[0], node.value[1], node.value[2], if (i + 1 == self.graph.len) "" else "," }) catch {
                self.setMessage("El grafo excede el buffer JSON de 8 KiB.");
                return;
            };
        }
        w.writeAll("  ],\n  \"edges\":[") catch return;
        var first = true;
        for (self.graph.nodes[0..self.graph.len], 0..) |node, to| {
            for (node.in, 0..) |source_opt, slot| if (source_opt) |from| {
                w.print("{s}{{\"from\":{d},\"to\":{d},\"slot\":{d}}}", .{ if (first) "" else ",", from, to, slot }) catch {
                    self.setMessage("El grafo excede el buffer JSON de 8 KiB.");
                    return;
                };
                first = false;
            };
        }
        w.writeAll("]\n}\n") catch return;
        const path = std.mem.sliceTo(self.graph_path[0..], 0);
        if (path.len == 0) {
            self.setMessage("Indica una ruta de salida para el JSON.");
            return;
        }
        std.Io.Dir.cwd().writeFile(io, .{ .sub_path = path, .data = storage[0..w.end] }) catch {
            self.setMessage("Error al guardar JSON; verifica la ruta y permisos.");
            return;
        };
        self.setMessage("Grafo JSON guardado.");
    }

    /// O(S): exporta el shader compilado tras comprobar estado y ruta.
    fn saveShader(self: *Panel, io: std.Io) void {
        if (!self.source_valid) {
            self.setMessage("Compila correctamente antes de exportar GLSL.");
            return;
        }
        const path = std.mem.sliceTo(self.export_path[0..], 0);
        if (path.len == 0) {
            self.setMessage("Indica una ruta de salida para GLSL.");
            return;
        }
        std.Io.Dir.cwd().writeFile(io, .{ .sub_path = path, .data = self.source[0..self.source_len] }) catch {
            self.setMessage("Error al exportar GLSL; verifica la ruta y permisos.");
            return;
        };
        self.setMessage("Shader exportado correctamente.");
    }

    /// O(1) con texto de estado acotado.
    fn setMessage(self: *Panel, value: []const u8) void {
        @memset(&self.message, 0);
        const count = @min(value.len, self.message.len - 1);
        @memcpy(self.message[0..count], value[0..count]);
    }

    /// O(1): invalida resultados previos tras una mutación real del snapshot.
    fn touchGraph(self: *Panel) void {
        self.graph_revision +%= 1;
        self.source_valid = false;
    }
};

fn pathBuffer(comptime value: []const u8) [256]u8 {
    var buffer: [256]u8 = @splat(0);
    @memcpy(buffer[0..value.len], value);
    return buffer;
}

/// O(1) para etiqueta constante por clase de nodo.
fn nodeLabel(kind: shading.NodeType) []const u8 {
    return switch (kind) {
        .output => "Salida de material",
        .float => "Constante float",
        .vec3 => "Vector 3D",
        .color => "Color lineal",
        .normal => "Normal de superficie",
        .view_dir => "Dirección de vista",
        .light_dir => "Dirección de luz",
        .time => "Tiempo de escena",
        .add => "Suma",
        .mul => "Producto",
        .mix => "Mezcla",
        .dot => "Producto punto",
        .cross => "Producto cruz",
        .normalize => "Normalizar",
        .sine => "Seno",
        .noise => "Ruido procedural",
        .fresnel => "Fresnel Schlick",
        .ggx_d => "Distribución GGX",
        .smith_g => "Geometría Smith",
    };
}

/// O(1) por nodo; recorre sólo sus tres slots fijos.
fn connectedSlots(node: shading.Node) u8 {
    var count: u8 = 0;
    for (node.in) |source| if (source != null) { count += 1; };
    return count;
}

/// O(1): etiqueta de serialización compatible y ampliada del schema ShaderForge v1.
fn jsonNodeType(kind: shading.NodeType) []const u8 {
    return switch (kind) {
        .output => "Output",
        .float => "Float",
        .vec3 => "Vec3",
        .color => "Color",
        .normal => "Normal",
        .view_dir => "ViewDir",
        .light_dir => "LightDir",
        .time => "Time",
        .add => "Add",
        .mul => "Mul",
        .mix => "Mix",
        .dot => "Dot",
        .cross => "Cross",
        .normalize => "Normalize",
        .sine => "Sine",
        .noise => "Noise",
        .fresnel => "FresnelSchlick",
        .ggx_d => "GGXDist",
        .smith_g => "SmithGeo",
    };
}
