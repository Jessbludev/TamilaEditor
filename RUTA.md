# Tamila: ruta y responsabilidades

## Responsabilidad
| Ruta | Dueño de | No hace |
|---|---|---|
| editor/ | ventana, bucle, eventos, paneles (Zig + ImGui) | estado ni formatos |
| core/ | estado: bus, shading, audio | UI |
| engine/zigine/ | render, assets, HMF; sin ventana dentro del editor | UI del editor |
| packages/tamila/ | crypto, packaging, network, store, ffi (Rust) | UI |
| tools/ | VCS, tool-api, adaptador Goose Language y utilidades | compilar el motor/editor |
| platform/ | perfiles de target, ABI de construcción, puerta de calidad y publicación por plataforma | estado del juego, UI, wire del formato |
| third_party/kati/ | serialización base | |
| Goose | lenguaje para herramientas del editor, generación procedural y módulos seleccionados de BloodIce; adaptador CLI en `tools/goose-language` | reemplazar el core Zig o requerir un agente externo |

## Orden
kati, crypto, packaging, network, store, tools, ffi, zigine, core, editor

## Módulos: estado (verify.sh en verde, Linux)
| Módulo | Estado |
|---|---|
| Rust (paquetes, tools, goose-language, build-orchestrator, hmf) | compila y pasa tests; Goose no instalado, sin smoke test |
| kati | secciones v2 (Zig) y pasos lib/cli; parche C/C++ pendiente |
| zigine + HMF | compila; lector HMF en zigine; falta src/bench |
| editor | viewport HMF, riel, ShaderForge, Tools; estructura Micro IDE definida, sin editor de texto conectado |
| platform/ | tests, puerta de calidad y ABI desde C en verde; platform-release sin ejecutar |
| core/audio | sin conectar a build.zig ni al editor |

## Siguientes, en orden
1. Micro IDE: editor de texto Goose, worker LSP, documentos y diagnósticos.
2. Build Orchestrator conectado a la IU y a platform/targets.
3. Outliner, Inspector y Timeline con datos del modelo cargado.
4. Viewport: PBR, morphs, skinning en GPU.
5. ffi (libtamila.a) y audio.

## Bloque Micro IDE: supervisor, ABI y pestañas (2026-12-30)
Hecho: supervisor LSP multihilo, ABI C (tools/ide-bridge), pestañas Code y Problems; probado con Goose v2026.8.
Uso: `zig build run -- archivo.goose`
Pendiente: varios documentos, aviso al cerrar sin guardar, pestaña Build (build_start/cancel en la ABI), Outliner/Inspector/Timeline.

Hecho después: aviso de cambios sin guardar, pestaña Build (`goose build` -> `build/`), Outliner, Inspector, Transform y Timeline con datos del modelo.
Pendiente: varios documentos, cancelar también el compilador C hijo, renombrar la barra de estado (datos fijos), edición de transformaciones.
