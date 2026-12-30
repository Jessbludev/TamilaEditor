# ShaderForge — editor nativo de materiales

## Responsabilidades

- **UI (Zig + ImGui):** `editor/shaderforge.zig` posee el estado del panel; `editor/panels.zig` lo monta en el dock del editor.
- **Modelo y generación:** `core/shading/graph.zig` es autoridad del grafo; capacidad fija de 64 nodos y 192 enlaces, generación GLSL 450.
- **Puente de widgets:** `editor/imgui_bridge.h/.cpp` expone controles C ABI pequeños; no conoce el grafo ni ejecuta compilación.
- **Compilación:** un worker de vida del panel recibe snapshot mediante `std.Io.Mutex`/`Condition`, compila fuera del frame loop y publica código/estado. Sólo el worker puede esperar; el hilo de UI sólo usa `tryLock` y no hace I/O de compilación.
- **Persistencia explícita:** el panel exporta el grafo JSON y el GLSL a rutas editables, únicamente tras acción del usuario. No guarda historial automático.

## Interacción

La biblioteca añade constantes, entradas de superficie/luz, operaciones vectoriales, PBR, Fresnel, GGX y Smith. Selección abre inspector con controles por tipo; el flujo de conexión separa origen y destino para preservar la intención. `Output` no se elimina. La validación detecta ciclos, referencias inválidas y salida ausente; los resultados de revisiones anteriores se descartan. ShaderForge aparece como pestaña central activa al arrancar.

## Contrato y rendimiento

Grafo exportado usa `schemas/shader_graph.schema.json` (versión 1, ampliación compatible con tipos nativos). GLSL se exporta a Vulkan GLSL 450. Topológico O(N+E); emisión O(N+E+S). N ≤ 64 y E ≤ 192, con buffers fijos. La generación es cold path de worker, no trabajo por frame. UI por frame O(Nv), Nv = nodos dibujados, sin logging ni telemetría.

## No responsabilidades / pendientes

El panel no posee backend de GPU, render preview 3D, reflexión de SPIR-V ni compilador de plataforma; muestra GLSL generado y valida la estructura del grafo. La carga desde disco de JSON, integración de historial undo/redo y vista material sobre viewport quedan pendientes. El runtime C++ de ShaderForge mantiene clustered lighting/GLB como herramientas del motor, no como lógica de UI.
