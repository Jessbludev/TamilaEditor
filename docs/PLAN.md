# TamilaEditor Lab — Plan de trabajo

> Estado: experimental. Solo 64 bits. Linux, Windows y macOS.
> Documento vivo: se actualiza cuando una decisión cambia o un presupuesto se mueve.

## 1. Qué se está construyendo

Un editor 3D multipropósito con paneles de edición profesionales por timeline y un
motor de juegos detrás, en tres lenguajes con una frontera clara:

| Capa | Lenguaje | Responsabilidad |
|---|---|---|
| Core | **Zig** | Autoridad de estado: escena (ECS SoA), esquema, render backend, físicas, audio, VM de blueprints, host Wasm, CAS de assets, MCP. |
| Editor | **Zig + ImGui** | Shell nativo, docks, paneles, gizmos, curve editor, grafos, hot reload de scripts. |
| Paquetes | **Rust** (C ABI) | crypto (BLAKE3, ed25519), packaging (.tpk), network (proto/ws/mqtt/rpc), store (manifest/cache/registry/host), MCP, VCS. |
| Shading y drivers | **C++** | ShaderForge: clustered lighting, PBR, partículas, export GLB, codegen de shaders. |

Frontera: **Rust y C++ no se hablan entre sí.** Todo cruza por la C ABI que genera
`cbindgen` (`include/tamila.h`) o por el socket local del editor.

## 2. Estado real verificado (2026-12-22)

- `packages/tamila` — workspace Cargo único, 139 tests, C ABI estable `libtamila.a`.
  Crates: crypto, packaging, network, store, tools. **Ningún crate tiene anotaciones de
  complejidad**: el coste de cada hot path es desconocido.
- `tools/` — `tool-api` (trait Tool, Command/Event, ToolHost), `version_control`
  implementado y `goose-language` (adaptador de proceso al CLI oficial); `formatter`,
  `shader_editor`, `macros` vacíos.
- `ShaderForge v0.2` — clustered lighting (grid 16×9×24, ≤32 luces/cluster), export
  GLB, preview en vivo. **Es el único módulo del proyecto con Big-O declarado**
  (`docs/BIGO.md`, cabeceras `include/sf/**`): el patrón a extender.
- Mockup de interfaz (`interfaz.html`, 1881 líneas): un solo `<style>` y un solo módulo
  JS de ~1300 líneas. 15 paneles identificados.
- Entorno de la entrega actual: Zig, Rust/Cargo, GLFW y OpenGL no están disponibles
  en PATH/pkg-config. No se puede repetir aquí la compilación ni afirmar que los tests
  pasen. Las notas históricas de compilaciones anteriores no describen este contenedor.
- `core/event/bus.zig` — **implementado y en verde**: bus SPSC de payloads planos con
  handles (índice + generación), 5 tests en verde incluido el caso multihilo. Es la
  base de la comunicación del engine con los módulos Goose (ADR-0001, ADR-0002).

## 3. Camino elegido

**Construir el shell nativo primero, sobre el que se cuelga todo lo demás.**

Alternativa descartada: empezar por el motor (render, físicas, animación). El motor sin
editor no se puede depurar, y el editor sin motor no tiene nada que editar. El shell
ImGui + docks es lo que convierte el mockup HTML en algo verificable, y fija la
estructura de paneles que el resto del proyecto consume.

Segundo eje: **la disciplina de Big-O entra por el panel Profiler**, no por un documento
aparte. El profiler del editor muestra el presupuesto por subsistema; la skill
`tamila-bigo` dice qué anotar y cómo medirlo. Así el coste no se conoce "a posteriori".

## 4. Fases

### Fase 0 — Entorno y toolchain (en curso)

| Herramienta | Estado | Nota |
|---|---|---|
| Zig 0.17.1 | ✅ instalado | `/workspace/.toolchain/zig/zig`; `ZIG_GLOBAL_CACHE_DIR=/root/.cache/zig` (si no, el cache cae en el NAS y un build de 20 s tarda minutos) |
| ImGui (docking) | ✅ vendorizado | `vendor/imgui` |
| GLFW 3.3 + OpenGL | ✅ headers | `libglfw3-dev`, `libgl1-mesa-dev` |
| Rust (stable) + cargo | ❌ no disponible en este entorno | instalar toolchain estable (MSRV según crates) |
| C++ toolchain | ✅ g++ 11 | para ShaderForge |

### Fase 1 — Shell del editor (cerrada)

- `build.zig` enlaza Zig + ImGui/GLFW por C ABI (`editor/imgui_bridge.h`).
- `editor/panels.zig` implementa los 15 paneles del mockup más la statusbar, cada uno
  una función Zig con su línea de complejidad.
- `editor/main.zig` es el bucle: `O(paneles visibles)` por frame.
- Compila, arranca bajo Xvfb y dibuja las zonas del mockup (captura en
  `docs/editor-shell.png`). La cadena C++ → C ABI → Zig está verificada.

#### Gotchas de Zig 0.17 (verificados compilando, no de memoria)

1. **`@cImport` ya no existe.** El puente C se traduce con `b.addTranslateC(...)` y se
   expone al Zig como `exe.root_module.addAnonymousImport("c", ...)` → `@import("c")`.
2. **`std.time.Timer` ya no existe.** El tiempo se saca de `std.Io.Timestamp.now(io, .boot)`
   (`.boot` es monotónico; `.real` salta con el reloj del sistema).
3. **`b.args` ya no existe** para pasar argumentos a un paso `run`: se usa
   `run.addPassthruArgs()` (`zig build run -- args`).
4. **`linkSystemLibrary` pide dos argumentos**: `linkSystemLibrary("glfw", .{})`.
5. **El dockspace de ImGui** solo existe con `IMGUI_ENABLE_DOCKING` (y la macro debe
   estar también en los flags de compilación de `imgui.cpp`), y sus funciones viven en
   `imgui_internal.h`, no en `imgui.h`.
6. **`ImGui::Begin` exige un frame activo**: el `DockBuilder` tiene que construirse
   dentro del frame, no antes del primero.
7. **`Begin`/`End` deben estar balanceados aunque `Begin` devuelva false**: si el panel
   hace `return` antes del `End`, ImGui protesta con "Missing EndChild()".
8. **El workspace está en un NAS**: sin `ZIG_GLOBAL_CACHE_DIR=/root/.cache/zig` y un
   `--cache-dir` local, un build de ImGui tarda minutos.

### Fase 2 — Contrato de paneles y SDK del editor

- **Bus de eventos**: `core/event/bus.zig` — hecho (ADR-0002). Es el único canal entre
  core, editor y módulos Goose.
- **Contrato de panel**: `id`, `título`, `mount(root)`, `update(state)`, `layout()`.
  El HTML reorganizado y la versión nativa implementan el mismo contrato → el mockup
  sigue siendo la referencia visual y el smoke test de la spec.
- **SDK de comunicación** (superficie estable, versionada):
  - `Commands` — mutaciones con `command_id` idempotente y entrada al undo-log binario.
  - `Queries` — lecturas sobre un snapshot con `version` (nunca estado vivo).
  - `Events` — notificaciones con `seq` monotónico; huecos detectables por el cliente.
  - Transporte: JSON-RPC 2.0 sobre stdio (MCP), TCP y WebSocket (remoto).
  - Todo mensaje lleva `schema`, `version` y `digest` (patrón ya existente en
    `tamila-proto` y `tamila-protocol`).
- **Un dueño por dato**: el core Zig escribe el estado; el editor y los plugins leen o
  piden. Dos escritores del mismo estado es un bug esperando su frame de producción.

### Fase 3 — Módulos del core (por orden)

`scene/` → `schema/` → `render/` → `physics/` → `audio/` → `vm/` → `assets/` → `wasm/` → `mcp/`

Cada módulo entra cuando el anterior está cerrado y medido. La lista de
`estructura.txt` es la referencia de folders; el contenido exacto se ajusta al
contrato de la Fase 2.

### Fase 4 — Reordenación del mockup HTML

El HTML es un monolito. Objetivo: que alguien que no lo escribió encuentre el panel que
necesita en menos de un minuto.

| Antes | Después |
|---|---|
| 1 `<style>` de ~360 líneas | `ui/theme.css` (tokens) + `ui/zones/*.css` (uno por zona) |
| 1 `<script type="module">` de ~1300 líneas | `ui/panels/*.js` (uno por panel) + `ui/app.js` (montaje) |
| IDs sueltos (`tab-timeline`, `vpCanvas`…) | ID derivado del panel: `panel.timeline.root` |
| Un `state` global | Estado por panel, con `mount`/`update` explícitos |

Orden de zonas conservado del original (Chrome → izquierda → centro → derecha →
inferior → statusbar) porque ya funciona y coincide con la disposición del dockspace.

## 5. Paneles (mapeo HTML → nativo)

| Zona | HTML | Nativo (Zig) |
|---|---|---|
| Chrome | `#menubar` `#toolbar` | `drawMenubar` `drawToolbar` |
| Izquierda | `#tab-outliner` `#tab-assets` | `drawOutliner` `drawAssets` |
| Centro | `#tab-viewport` `#tab-uv` `#tab-shader` | `drawViewport` `drawUV` `drawShader` |
| Derecha | `#tab-inspector` `#tab-transform` `#tab-material` `#tab-rig` | `drawInspector` `drawTransform` `drawMaterial` `drawRig` |
| Inferior | `#tab-timeline` `#tab-curves` `#tab-audio` `#tab-console` `#tab-profiler` | `drawTimeline` `drawCurves` `drawAudio` `drawConsole` `drawProfiler` |
| Estado | `#statusbar` | en `main.zig` (pendiente) |

## 6. Disciplina Big-O (transversal)

Skill: `.skills/tamila-bigo` (creada en esta sesión). Reglas del proyecto:

1. Toda función de un módulo con hot path declara su complejidad en la línea de la
   firma, con el formato de `ShaderForge/include/sf/**`.
2. Los módulos declaran un bloque `BIG O por frame:` con una línea por operación.
3. Todo cambio de complejidad se registra en `docs/BIGO.md` y en una línea de log.
4. Barrido automático: `node .skills/tamila-bigo/scripts/bigo-scan.mjs --root <repo> --mode all`.

Pendiente: pasar el barrido sobre `packages/tamila` y `ShaderForge` y cerrar los
candidatos reales. Los dos primeros que el barrido ya señalaba y que están verificados
a mano: `ChunkCache::get` (O(L) por acierto de LRU) y `TreeIndex::glob` (O(files·d²)).

## 7. Empaquetado multiplataforma

Solo 64 bits. Un binario por plataforma, sin runtime externo más allá de las libs del
sistema.

| Plataforma | Artefacto | Notas |
|---|---|---|
| Linux x86_64 | `.tar.gz` + AppImage | glibc 2.31+; AppImage con GLFW/OpenGL empaquetados |
| Windows x86_64 | `.zip` (exe + dll) | MSVC runtime en el paquete; firma fuera de alcance |
| macOS universal2 | `.app` + `.dmg` | **arm64 + x86_64**: universal2 desde Zig |

- Cross-compilación desde Linux con Zig para Windows y macOS 64 bits.
- macOS exige el SDK de Apple para el link final → el `.dmg` se firma en un runner macOS
  (el binario sí se puede cross-compilar desde Linux).
- Rust: `cargo build --target x86_64-pc-windows-msvc` / `aarch64-apple-darwin` con los
  targets instalados; la C ABI estática se enlaza en el `build.zig` de cada target.

## 8. Decisiones tomadas (cerradas el 2026-12-24)

| # | Decisión | Registro |
|---|---|---|
| 1 | **Goose** se integra como lenguaje para herramientas del editor, generación procedural y módulos seleccionados de lógica de BloodIce. El core Zig se conserva; la interoperabilidad usa C ABI y contratos de eventos planos. No se incorpora un agente externo ni ACP. | [ADR-0001](DECISIONS/ADR-0001-goose.md) |
| 2 | **GLFW** para ventana y eventos. **Un solo proceso**: nada de procesos independientes ni ida y vuelta entre APIs; **payloads planos** y **handles** (índice + generación) en vez de punteros crudos; paralelismo por hilos con colas tipadas. | [ADR-0002](DECISIONS/ADR-0002-ventana-y-eventos.md) |
| 3 | **Vulkan** como backend principal, con **capa Metal** para el macOS experimental y **OpenGL** como segundo backend. **Mesa/llvmpipe** para validación sin GPU, más adelante. Objetivos ahora: **Windows y Linux**. | [ADR-0003](DECISIONS/ADR-0003-render-backend.md) |
| 4 | **60 fps** (16,67 ms) de presupuesto base. 90/120 fps solo cuando el detalle sea requisito técnico, y entonces como **modo con su propia tabla**, no como ajuste global. | [ADR-0004](DECISIONS/ADR-0004-presupuesto.md) |

### Goose como lenguaje integrado (referencia: aardappel/goose)

Goose se incorpora como lenguaje para módulos del editor y del juego, con especial
atención a herramientas de generación procedural: terreno, biomas, geometría y datos
espaciales. No queda restringido a lógica secundaria de interfaz.

La primera capa de integración existe en `tools/goose-language`: descubrimiento del CLI,
consulta de versión, `check --offline`, emisión de C + depfile e inicio de `goose lsp`.
El crate está incluido en el workspace `tools`; todavía falta conectarlo al host del editor,
implementar el cliente JSON-RPC/LSP y el Build Orchestrator. El enlace C debe respetar el
runtime hash de Goose y sus reglas de `--header`/`export fn`; no se asume que cada C emitido
sea autónomo ni que múltiples módulos compartan runtime sin validación.

La interoperabilidad utiliza C ABI y payloads planos. El bus `core/event/bus.zig` es una
base de comunicación, no una integración de ejecución terminada. Diseño completo en
[GOOSE-INTEGRATION.md](GOOSE-INTEGRATION.md).

### Pendientes de Goose

- Integrar y versionar el compilador Goose en el Build Orchestrator.
- Validar paquetes y dependencias oficiales (`goose_gfx`, `goose_physics`, etc.) antes
de incorporarlos como dependencias del proyecto.
- Enlazar y probar las funciones ABI con el bus real.
- Añadir diagnósticos, navegación y compilación incremental al editor.

## 9. Puertas de verificación

| Fase | Puerta |
|---|---|
| 0 | `zig version` = 0.17.1; `zig build` sin errores; cache fuera del NAS |
| 1 | El binario arranca bajo Xvfb y dibuja los 18 docks; captura del frame |
| 2 | Un comando de prueba con `command_id` repetido no duplica estado; un evento perdido se detecta por `seq` |
| 2b | `zig test core/event/bus.zig`: 5/5 en verde, incluido el caso SPSC con hilo productor y consumidor |
| 3 | Cada módulo cierra con su bloque `BIG O por frame:` y su fila en `docs/BIGO.md` |
| 4 | El HTML reorganizado monta los mismos paneles con los mismos ids derivados |

## 10. Evaluación de la skill `tamila-bigo` (round 1)

Dos subagentes resolvieron el mismo encargo real (el buscador de assets con 20 000
archivos): uno con la skill, otro sin ella. Ambos acertaron el diagnóstico; lo que
distingue la skill es la **disciplina del entregable**, no la profundidad del análisis.

| Dimensión | Con skill | Sin skill (baseline) |
|---|---|---|
| Diagnóstico del Big-O | Correcto: `find_by_name` O(files·L) + 1 alloc/archivo; `glob` combinatorio en el nº de `**` | Correcto y **más fino**: además cazó el tercer culpable (118 000 `lstat` por reindexado) |
| Medición | Conteos elementales en Python (sin toolchain Rust) | Transliteró a Zig y midió p50/p99 con el arnés del proyecto: 27.1 ms → 3.2 ms en el peor patrón |
| Cambio aplicado | **Sí**: código + test de equivalencia con el matcher viejo como oráculo | **No**: solo análisis y propuesta |
| Contrato de salida | **Sí**: tabla de complejidad con veredicto, `docs/BIGO.md`, línea de log, `MAP.md` creado al faltar | Parcial: sin registro, sin log, sin mapa |
| Honestidad de cifras | "hipótesis" explícito donde no midió | Igual de honesto |

**Tres cambios que la evaluación destapó**, ya incorporados a la skill:

1. `patterns.md`: el matcher de glob por **dos punteros con reanudación** (`star`/`mark`)
   da **O(d + l) plano en el nº de `**`**, y es más simple que memoizar los estados
   fallidos (O(d·l²)). El ejemplo trabajado se corrigió.
2. `criteria.md`: **Big-O tiene tres dimensiones** — instrucciones, asignaciones y syscalls.
   Una función puede no cambiar su Big-O y aun así ser el problema.
3. `criteria.md`: **la función señalada puede no ser la culpable**; hay que medir la ruta
   completa (el reindexado de 171 ms estaba aguas arriba de los matchers).

## 11. Siguiente paso

Cerrar la Fase 1 (binario que corre y muestra los 15 paneles bajo Xvfb con captura) y
contestar las 4 decisiones abiertas de la sección 8. Con eso, la Fase 2 — contrato de
paneles y SDK de comunicación — tiene la base sobre la que escribir.

## Micro IDE (diseño 2026-12-30)

La jerarquía, responsabilidades, ciclo LSP, contrato de documentos, Build Orchestrator y ABI futura están definidos en [`IDE-ARCHITECTURE.md`](IDE-ARCHITECTURE.md) y ADR-0006. La fase actual es estructura/contratos; la conexión runtime queda para la siguiente fase.
