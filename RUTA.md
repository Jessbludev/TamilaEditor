# Tamila: ruta y responsabilidades

## Responsabilidad
| Ruta | Dueño de | No hace |
|---|---|---|
| editor/ | ventana, bucle, eventos, paneles (Zig + ImGui) | estado ni formatos |
| core/ | estado: bus, shading, audio | UI |
| engine/zigine/ | render, assets, HMF; sin ventana dentro del editor | UI del editor |
| packages/tamila/ | crypto, packaging, network, store, ffi (Rust) | UI |
| tools/ | VCS, tool-api, adaptador Goose Language, motor de pelo (hebras) y utilidades | compilar el motor/editor |
| platform/ | perfiles de target, ABI de construcción, puerta de calidad y publicación por plataforma | estado del juego, UI, wire del formato |
| third_party/kati/ | serialización base | |
| Goose | lenguaje para herramientas del editor, generación procedural y módulos seleccionados de BloodIce; adaptador CLI en `tools/goose-language` | reemplazar el core Zig o requerir un agente externo |

## Orden
kati, crypto, packaging, network, store, tools, ffi, zigine, core, editor

## Módulos: estado
| Módulo | Estado |
|---|---|
| Paquetes y tools (Rust) | compilan y pasan tests |
| kati | secciones v2 en Zig; C, C++ y Rust pendientes |
| zigine + HMF | compila; falta `src/bench`, fuera del build por defecto |
| editor | viewport HMF, escena, ShaderForge, Code, Problems y Build |
| platform/ | tests, escáner y ABI en verde; `platform-release` sin ejecutar |
| core/audio | banco sobre Kati, reproducción de eventos y bake Lua (`zig build test`); sin salida a dispositivo ni conexión al editor |

## Pendiente, en orden
1. IDE: varios documentos; cancelar también el compilador C hijo.
2. Viewport: PBR, morphs, skinning en GPU; editar transformaciones.
3. Curvas, mezclador de audio y herramientas procedurales.
4. ffi: enlazar `libtamila.a`.
