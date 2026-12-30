# Gen Demo – ejemplos verificados del MCP-Material

Este directorio contiene **artefactos generados y validados** del pipeline
(texturas + terreno + export glTF), más viewers HTML.

## Archivos

| Archivo | Descripción |
|---------|-------------|
| `albedo.png` | Textura albedo 256² (seed 42) |
| `normal.png` | Normal map 256² |
| `terrain.obj` | Terreno 64² en Wavefront OBJ |
| `terrain.glb` | Mismo terreno en Binary glTF 2.0 |
| `viewer.html` | Visor 3D (three.js) del `.glb` |
| `textures.html` | Vista lado a lado de las texturas |
| `REPORT.json` | Checksums + resultados de tests |

## Cómo ver

1. **Texturas:** abre `textures.html` en el navegador.
2. **Terreno 3D:** sirve la carpeta por HTTP (los módulos ES requieren origen):

```bash
cd examples/gen_demo
python3 -m http.server 8765
# → http://localhost:8765/viewer.html
# → http://localhost:8765/textures.html
```

## Regenerar (Python, sin Zig)

```bash
# desde la raíz del repo, el script de demo está embebido en el historial;
# o usa el CLI Zig cuando tengas el toolchain:
zig build gen -- texture --size 256 --seed 42 --out ./examples/gen_demo
zig build gen -- terrain --res 64 --seed 42 --out ./examples/gen_demo/terrain.glb
```

## Tests que pasaron

- Determinismo (mismo seed → mismos bytes)
- Canal alpha = 255
- Normales mayoritariamente hacia arriba
- Heightmap en [0, 1]
- Topología mesh 64² → 4096 verts, 23814 índices
- Magic `glTF` + estructura de chunks JSON/BIN válida
- Accessors POSITION/NORMAL/TEXCOORD_0/COLOR_0 presentes

## Equivalencia con Zig

La lógica de este demo (FBM → albedo/normal → heightmap mesh → GLB)
refleja `src/gen/texture/` + `src/gen/mesh/heightmap.zig` + `src/gen/export/gltf.zig`.
Con Zig instalado, `zig build test` y `zig build gen` producen el mismo tipo de salidas.
