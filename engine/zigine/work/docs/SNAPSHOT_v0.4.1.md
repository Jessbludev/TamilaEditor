# SNAPSHOT_v0.4.1 – Demo verificado + tests

**Fecha:** 2026-10-15

## Qué se añadió

- `examples/gen_demo/` con artefactos reales:
  - albedo.png, normal.png (256², seed 42)
  - terrain.obj, terrain.glb (64²)
  - viewer.html (three.js), textures.html
  - REPORT.json (checksums)
  - run_tests.py (14 checks, todos PASS)
- `examples/gen_terrain_example.zig` — uso de la API en código

## Validación realizada (sin toolchain Zig en CI)

1. Determinismo de ruido/texturas
2. Alpha = 255, normales hacia arriba, height ∈ [0,1]
3. Topología mesh correcta
4. GLB: magic, version, length, chunks JSON/BIN
5. Accessors POSITION, NORMAL, TEXCOORD_0, COLOR_0

## Cómo reproducir con Zig

```bash
zig build test
zig build gen -- texture --size 256 --seed 42 --out ./examples/gen_demo
zig build gen -- terrain --res 64 --seed 42 --out ./examples/gen_demo/terrain.glb
```
