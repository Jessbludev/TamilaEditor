# Tamila

Editor nativo del motor Zigine: interfaz en Zig + Dear ImGui, paquetes y herramientas en Rust.

## Qué hace hoy
- Viewport 3D de modelos HMF con animación, Outliner, Inspector, Transform y Timeline.
- ShaderForge: grafo de materiales a GLSL 450.
- Micro IDE para [Goose](https://github.com/aardappel/goose): pestañas Code, Problems y Build.

Estado: experimental, probado solo en Linux x86_64.

## Requisitos
- Zig 0.17.1 y Rust 1.91 o superior.
- GLFW y OpenGL (`libglfw3-dev libgl1-mesa-dev`).
- Opcional, para el Micro IDE: `goose` en el `PATH` o en `TAMILA_GOOSE_COMPILER`.

## Uso
```bash
zig build run -- modelo.hmf archivo.goose   # ambos argumentos son opcionales
./verify.sh                                 # compila y prueba todos los módulos
```

## Estructura
| Ruta | Contenido |
|---|---|
| `editor/` | Ventana, paneles, viewport y Micro IDE |
| `core/` | Bus de eventos, shading y audio |
| `engine/zigine/` | Motor y lector HMF |
| `packages/tamila/` | crypto, packaging, network, store y ffi (Rust) |
| `tools/` | VCS, Goose, build, HMF y escáner |
| `tools/audio_bake/` | Bake de bancos de audio desde Lua (solo authoring) |
| `tools/audio_play/` | Reproduce un banco `.pbr` en el dispositivo de audio |
| `platform/` | Perfiles de target y publicación |
| `third_party/kati/`, `vendor/` | Dependencias incluidas |

Más detalle: [RUTA.md](RUTA.md), [MAP.md](MAP.md), [formato HMF](docs/formats/HMF.md) y [arquitectura del IDE](docs/IDE-ARCHITECTURE.md).

## Contribuir
La CI revisa que las líneas nuevas no traigan caracteres ocultos (invisibles, bidi) y ejecuta `verify.sh`. Para revisarlo antes de subir:

```bash
python3 tools/kati-scan/scanner/scan_changes.py origin/main
```

## Licencia
[Apache 2.0](LICENSE). El código incluido de terceros y `engine/zigine/` (MIT) conservan sus propias licencias.
