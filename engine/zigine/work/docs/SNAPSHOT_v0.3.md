# SNAPSHOT_v0.3 – Heightmap → Mesh

**Fecha:** 2026-10-15  
**Base:** SNAPSHOT_v0.2 (core + gen unificado)

## Cambios

1. **`src/gen/mesh/heightmap.zig`**
   - `generateHeightmap` → `[]f32` en [0,1]
   - `meshFromHeightmap` / `generateTerrainMesh` → `scene.Mesh` (position, normal, uv, color)
   - Normales por promedio de caras
   - `writeObj` para validación sin glTF

2. **Trait** `TerrainGeneratorNode` implementa `GeneratorNodeTrait` (mismo patrón que texturas).

3. **CLI**
   ```bash
   zig build gen -- terrain --res 64 --seed 42 --out ./out/terrain.obj
   ```

4. **Tests** en `all_tests.zig`: size/range, vertex counts, trait dispatch.

## Validación

```bash
cd zigine
zig build test
zig build gen -- texture --size 128 --seed 1 --out ./out/tex
zig build gen -- terrain --res 64 --seed 1 --out ./out/terrain.obj
```

## API

```zig
var mesh = try zigine.gen.generateTerrainMesh(allocator, .{
    .resolution = 64,
    .size = 32,
    .height_scale = 8,
    .seed = 42,
});
defer mesh.deinit();
```

## Próximo

- Tiles paralelos vía `job.ThreadPool`
- Export glTF (tinygltf)
- Panel visual en editor
