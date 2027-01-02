# MAP — Tamila Editor Lab

Mapa mínimo de propiedad y coste. Core/editor son Zig; render UI es ImGui/GLFW detrás de C ABI; ShaderForge conserva límites estáticos y trabajo pesado fuera del frame.

| Archivo | Responsabilidad / dueño | Ruta y presupuesto | Invariante |
|---|---|---|---|
| `editor/main.zig` | Ciclo de vida UI y paneles; dueño: shell Zig | Frame a 60 fps; O(paneles visibles) | Sin logs ni telemetría. Un solo panel ShaderForge por ventana. |
| `editor/ide/host.zig` | Documento, Code y Problems | Por frame O(líneas + problemas); ≤256 KiB | Sin E/S ni esperas en el frame, salvo Abrir/Guardar |
| `tools/ide-bridge`, `goose-language/src/supervisor.rs` | ABI C y supervisor LSP | Hilos propios, colas acotadas | La UI solo encola y drena |
| `editor/viewport.zig`, `viewport_gl.cpp` | Carga HMF, animación, skinning y paneles de escena | Carga en hilo; skinning O(vértices), materiales O(M) y rig O(A+S) por frame al mostrarse | GL solo en el hilo de UI |
| `core/audio/runtime.zig`, `graph.zig`, `spsc.zig` | Runtime de audio, grafo y comandos control→audio | Quantum Q=128; 2,67 ms a 48 kHz; N≤8; O(N·Q+K), sin alloc/lock en callback | Eventos del banco sample-accurate; comandos FIFO al inicio del quantum (`Command.frame` es metadato); K puede agrupar hasta 65.536 eventos más 1.024 comandos; deadline/p99 no medido |
| `core/audio/bank/*.zig`, `tools/audio_bake/bake.zig` | Banco PBR zero-copy y bake Lua; dueño: core/audio + tools | Cold path; reader O(S²+bytes+E+A+G+D), S≤64; bake O(script+E log E+bytes) | Bake: 65.536 eventos, 32 MiB Lua, 50 M instrucciones; runtime no enlaza Lua |
| `tools/kati-scan/scanner/scan_changes.py` | Caracteres ocultos en líneas nuevas (CI) | O(diff) | Mismas reglas y política que el escaneo completo |
| `editor/panels.zig` | Montaje de docks del editor; dueño: editor Zig | Por frame; ShaderForge O(Nv), Nv ≤ 64 | UI no genera shader ni consulta datos remotos. |
| `editor/shaderforge.zig` | Estado de edición, controles, export y worker; dueño: módulo ShaderForge Zig | Draw O(Nv); operaciones de archivo sólo por acción | Graph es snapshot; UI sólo sondea worker con `tryLock`; no compila en frame. |
| `editor/imgui_bridge.h/.cpp` | Widgets mínimos C ABI, ventana, tema y docks; dueño: shell C++ | Widgets O(1), eventos O(eventos pendientes) | Nada de lógica ShaderForge ni salida de logs. |
| `editor/ide/*.zig` | Host del Micro IDE: workspace, documentos, diagnósticos, lifecycle y estado de build; dueño: editor Zig | Frame: O(eventos consumidos), colas acotadas | Sin I/O de procesos ni framing JSON-RPC en hilo UI. |
| `core/shading/graph.zig` | Grafo fijo y emisor GLSL Vulkan; dueño: core shading | Cold path O(N+E+S), N ≤ 64, E ≤ 192 | Sin malloc; validar referencias, ciclos y salida antes de exportar. |
| `tools/shader_editor/README.md` | Contratos, límites y responsabilidades | Documentación | Persistencia/compilación GPU/revisión SPIR-V fuera del panel actual. |
| `tools/shader_editor/schemas/shader_graph.schema.json` | Contrato interoperable de grafo v1 | E/S cold path | IDs contiguos; tipos nativos añadidos a schema v1. |
| `tools/hebras/src` | Motor de pelo: scalp, guias, instancias de 32 B, deformacion y export GLB/VRM; dueno: tool hebras | Generar O(H); deformar O(G·C); evaluar O(S) por hebra | Sin dependencias externas; el dorado de `tests/golden` fija el comportamiento |
| `artifacts/viewers/hebras/src` | Espejo del motor para el visor; usa el mismo RNG, la misma rejilla y el mismo cuero (dato); dueño: tool hebras | Atado de hebra a guias O(H) con rejilla; ribbons O(cintas·S) | La puerta de paridad compara con el dorado: desviacion maxima <= 1e-6 |
| `docs/BIGO.md`, `docs/LOG/2026-12.md` | Registro de complejidad y cambios | Cold path | No inventar tiempos; anotar hipótesis si no se midió. |
| `platform/targets/*.json` | Perfil de target: triple, toolchain, artefactos, features; dueño: capa de plataforma | Cold path; O(n) perfiles por publicación | Un perfil por target y el manifiesto se genera de aquí, no al revés |
| `platform/sdk/src/abi.zig`, `platform/sdk/include/kati_build.h` | ABI C de la capa de plataforma; dueño: capa de plataforma | Cold path; O(n) targets por consulta | El enum de estado sólo crece y toda cadena cruza en buffer del llamante |
| `platform/release/src/release.zig` | Generador de publicación por target; dueño: capa de plataforma | Cold path; O(A) por artefacto | Fail closed: sin toolchain el target queda not_built con su motivo |
| `tools/kati-scan/src/scan.zig`, `tools/kati-scan/scanner/*.py` | Puerta de calidad del repositorio; dueño: tools | Cold path; O(B) por fichero, con podado de los excluidos | La política decide las exclusiones y las dos pasadas ven el mismo árbol |
| `platform/policy/scan-policy.json` | Qué se excluye del escaneo; dueño: capa de plataforma | Cold path; se lee una vez por pasada | Las dos pasadas interpretan los patrones igual |

## Presupuesto e instrumentación

Presupuesto de referencia: 16,67 ms a 60 fps. No se capturan p50/p99, trazas, eventos de uso ni logs en este trabajo. El worker compila bajo cotas conocidas de N/E y queda fuera del presupuesto de UI; sin medición de hardware usuario, tiempo p50/p99 sigue pendiente.
