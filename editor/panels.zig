// panels.zig — paneles del editor, uno por zona del diseño de la interfaz.
//
// Cada panel es una función Zig que dibuja su dock. La lista y la posición siguen
// el mockup HTML: izquierda (Outliner, Assets), centro (Viewport, UV, Shader),
// derecha (Inspector, Transform, Material, Rig), abajo (Timeline, Curves, Audio,
// Console, Profiler), arriba (Menubar, Toolbar) y abajo la barra de estado.
//
// BIG O por frame:
//   Dibujado de paneles : O(paneles visibles), 18 docks actuales.
//   Widgets estáticos   : O(1) por widget.
//   ShaderForge         : O(Nv), Nv ≤ 64; compilación O(N+E+S) fuera del frame.
//   Timeline            : O(clips visibles) al conectar el core.
//   Console / Profiler  : O(1), sólo informan política y presupuesto fijo.
//
// Los paneles no reservan memoria ni copias por frame: ImGui es append-only y el
// estado vive en el core.

const std = @import("std");
// Módulo generado por "zig translate-c" sobre editor/imgui_bridge.h (ver build.zig).
const builtin = @import("builtin");
const c = @import("c");
const viewport = @import("viewport.zig");
const shaderforge = @import("shaderforge.zig");

fn begin(ui: ?*c.TamilaUi, name: [*:0]const u8, flags: c_int) bool {
    return c.tamila_ui_begin(ui, name, flags);
}

fn end(ui: ?*c.TamilaUi) void {
    c.tamila_ui_end(ui);
}

fn text(ui: ?*c.TamilaUi, s: [*:0]const u8) void {
    c.tamila_ui_text(ui, s);
}

/// Barra superior: marca, documento activo y objetivo de plataforma.
/// O(1): 3 etiquetas fijas.
const platform = @tagName(builtin.os.tag) ++ " " ++ @tagName(builtin.cpu.arch);

fn drawMenubar(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Menubar", c.TAMILA_UI_FLAG_NO_TITLE_BAR | c.TAMILA_UI_FLAG_NO_SCROLLBAR | c.TAMILA_UI_FLAG_NO_MOVE);
    defer end(ui);
    if (!open) return;
    text(ui, "TAMILA");
    c.tamila_ui_same_line(ui);
    var buf: [200]u8 = undefined;
    const line = std.fmt.bufPrintSentinel(&buf, "  |  {s}  |  {s}", .{ viewport.modelName(), platform }, 0) catch return;
    text(ui, line.ptr);
}

/// Herramientas: selección, gizmos y snapping.
/// O(1): 4 botones y un separador.
fn drawToolbar(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Toolbar", c.TAMILA_UI_FLAG_NO_TITLE_BAR | c.TAMILA_UI_FLAG_NO_SCROLLBAR | c.TAMILA_UI_FLAG_NO_MOVE);
    defer end(ui); // ImGui exige Begin/End balanceados aunque Begin devuelva false
    if (!open) return;
    _ = c.tamila_ui_button(ui, "Seleccionar");
    c.tamila_ui_same_line(ui);
    _ = c.tamila_ui_button(ui, "Mover");
    c.tamila_ui_same_line(ui);
    _ = c.tamila_ui_button(ui, "Rotar");
    c.tamila_ui_same_line(ui);
    _ = c.tamila_ui_button(ui, "Escalar");
    c.tamila_ui_same_line(ui);
    c.tamila_ui_separator(ui);
    _ = c.tamila_ui_button(ui, "Snap");
}

/// Jerarquía de la escena.
/// O(nodos visibles) cuando se conecte la escena real; hoy O(1) con 4 nodos fijos.
fn drawOutliner(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Outliner", 0);
    defer end(ui);
    if (open) viewport.drawOutliner(ui);
}

/// Navegador de assets.
/// O(assets visibles) cuando se conecte el índice; hoy O(1).
fn drawAssets(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Assets", 0);
    defer end(ui); // ImGui exige Begin/End balanceados aunque Begin devuelva false
    if (!open) return;
    text(ui, "Assets");
    c.tamila_ui_separator(ui);
    text(ui, "  modelos/");
    text(ui, "  texturas/");
    text(ui, "  audio/");
}

fn drawViewport(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Viewport", 0);
    defer end(ui);
    if (!open) return;
    viewport.draw(ui);
}

/// Editor de UV.
/// O(1) hoy; O(malla) al pintar sobre la malla.
fn drawUV(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "UV", 0);
    defer end(ui); // ImGui exige Begin/End balanceados aunque Begin devuelva false
    if (!open) return;
    text(ui, "UV");
    c.tamila_ui_separator(ui);
    text(ui, "  [canvas UV]");
}

/// Editor ShaderForge nativo; generación GLSL corre fuera del hilo de frame.
/// O(N visibles) al dibujar; compile O(N+E+S) en un worker dedicado.
fn drawShader(ui: ?*c.TamilaUi, panel: *shaderforge.Panel, io: std.Io) void {
    panel.draw(ui, io);
}

/// Inspector genérico.
/// O(propiedades del objeto) cuando se conecte el schema; hoy O(1).
fn drawInspector(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Inspector", 0);
    defer end(ui);
    if (open) viewport.drawInspector(ui);
}

/// Transform del objeto seleccionado.
/// O(1): 9 componentes fijos.
fn drawTransform(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Transform", 0);
    defer end(ui);
    if (open) viewport.drawTransform(ui);
}

/// Material PBR.
/// O(1): 4 parámetros fijos.
fn drawMaterial(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Material", 0);
    defer end(ui);
    if (!open) return;
    viewport.drawMaterial(ui);
}

/// Datos del esqueleto.
/// O(huesos) al conectar el clip; hoy O(1).
fn drawRig(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Rig", 0);
    defer end(ui);
    if (!open) return;
    viewport.drawRig(ui);
}

/// Timeline de animación.
/// O(clips visibles) al conectar el core; hoy O(1) con 3 clips fijos.
fn drawTimeline(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Timeline", 0);
    defer end(ui);
    if (open) viewport.drawTimeline(ui);
}

/// Editor de curvas.
/// O(curvas visibles) al conectar el core; hoy O(1).
fn drawCurves(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Curves", 0);
    defer end(ui);
    if (!open) return;
    text(ui, "Editor de curvas: todavía no implementado.");
}

/// Mezclador de audio.
/// O(buses) al conectar el mixer; hoy O(1).
fn drawAudio(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Audio", 0);
    defer end(ui);
    if (!open) return;
    text(ui, "Mezclador sin conectar.");
    text(ui, "El motor de audio está en core/audio.");
}

/// Consola del editor.
/// O(líneas en buffer), acotado a 1000 por el core.
fn drawConsole(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Console", 0);
    defer end(ui); // ImGui exige Begin/End balanceados aunque Begin devuelva false
    if (!open) return;
    text(ui, "Consola del sistema");
    c.tamila_ui_separator(ui);
    text(ui, "Registro de eventos deshabilitado por política del proyecto.");
    text(ui, "No se almacenan logs ni datos de uso.");
}

/// Perfilador: el panel donde vive el presupuesto por frame.
/// O(1): muestra presupuesto de diseño estático; no recopila métricas.
fn drawProfiler(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Profiler", 0);
    defer end(ui); // ImGui exige Begin/End balanceados aunque Begin devuelva false
    if (!open) return;
    text(ui, "Profiler");
    c.tamila_ui_separator(ui);
    text(ui, "Telemetría y muestreo desactivados por política del proyecto.");
    text(ui, "Presupuesto de diseño: 16.67 ms @ 60 fps (referencia estática).");
}


/// Selector del espacio de herramientas. La vista ya está integrada en el shell;
/// el estado de compilador/servicios seguirá marcado como pendiente hasta conectar
/// el adaptador Rust tamila-goose y el Build Orchestrator al ciclo de vida del editor.
const ToolSection = enum { goose, procedural, build };
var selected_tool: ToolSection = .goose;

/// Panel de herramientas integrado en el dock inferior.
/// O(1): tres botones y un bloque de estado fijo.
fn drawTools(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Tools", 0);
    defer end(ui);
    if (!open) return;

    if (c.tamila_ui_button(ui, "Goose Language")) selected_tool = .goose;
    c.tamila_ui_same_line(ui);
    if (c.tamila_ui_button(ui, "Procedural")) selected_tool = .procedural;
    c.tamila_ui_same_line(ui);
    if (c.tamila_ui_button(ui, "Build & Packaging")) selected_tool = .build;
    c.tamila_ui_separator(ui);

    switch (selected_tool) {
        .goose => {
            text(ui, "Goose Language (aardappel/goose)");
            text(ui, "Editor en la pestaña Code, diagnósticos en Problems.");
            text(ui, "Compilación en la pestaña Build.");
        },
        .procedural => {
            text(ui, "Herramientas procedurales: todavía no implementadas.");
        },
        .build => {
            text(ui, "Build & Packaging");
            text(ui, "La pestaña Build compila el archivo .goose abierto para este equipo.");
            text(ui, "Perfiles por plataforma: platform/targets.");
        },
    }
}

/// Barra de estado: documento, plataforma y presupuesto del frame.
/// O(1): una linea de texto fija.
fn drawStatusbar(ui: ?*c.TamilaUi) void {
    const open = begin(ui, "Statusbar", c.TAMILA_UI_FLAG_NO_TITLE_BAR | c.TAMILA_UI_FLAG_NO_SCROLLBAR | c.TAMILA_UI_FLAG_NO_MOVE);
    defer end(ui);
    if (!open) return;
    var buf: [256]u8 = undefined;
    const line = std.fmt.bufPrintSentinel(&buf, "{s}  |  {s}  |  presupuesto de diseño 16.67 ms @ 60 fps  |  sin telemetría", .{ viewport.modelName(), platform }, 0) catch return;
    text(ui, line.ptr);
}

/// Dibuja el frame completo.
/// O(paneles visibles) = O(1) hoy: 18 docks de coste constante.
pub fn drawFrame(ui: ?*c.TamilaUi, shader_panel: *shaderforge.Panel, io: std.Io) void {
    c.tamila_ui_rail(ui);
    drawMenubar(ui);
    drawToolbar(ui);
    drawOutliner(ui);
    drawAssets(ui);
    drawShader(ui, shader_panel, io);
    drawViewport(ui);
    drawUV(ui);
    drawInspector(ui);
    drawTransform(ui);
    drawMaterial(ui);
    drawRig(ui);
    drawTimeline(ui);
    drawCurves(ui);
    drawAudio(ui);
    drawConsole(ui);
    drawProfiler(ui);
    drawTools(ui);
    drawStatusbar(ui);
}
