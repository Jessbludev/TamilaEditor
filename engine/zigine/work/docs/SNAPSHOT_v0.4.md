# SNAPSHOT_v0.4 – Export glTF / GLB

**Fecha:** 2026-10-15  
**Base:** SNAPSHOT_v0.3

## Cambios

1. **`src/gen/export/gltf.zig`** – escritor glTF 2.0 puro Zig
   - `writeGlb` → archivo único binario
   - `writeGltf` → `.gltf` + `.bin`
   - Atributos: POSITION, NORMAL, TEXCOORD_0, COLOR_0
   - Material PBR (baseColorFactor, metallic, roughness)
   - Texturas opcionales (`albedo_uri`, `normal_uri`)

2. **CLI**
   ```bash
   zig build gen -- terrain --res 64 --out ./out/t.glb
   zig build gen -- terrain --res 64 --format gltf --albedo albedo.png --out ./out/t.gltf
   zig build gen -- terrain --res 64 --format obj --out ./out/t.obj
   ```

3. **API**
   ```zig
   try zigine.gen.writeGlb("out.glb", &mesh, .{ .mesh_name = "terrain" });
   try zigine.gen.writeGltf("out.gltf", &mesh, .{ .albedo_uri = "albedo.png" });
   ```

4. **Tests** – magic glTF + tamaño mínimo del .glb

## Notas

- No se usa tinygltf para *export* (solo sería necesario para *import*).
- El .glb es válido para Blender, Godot, three.js, etc.
- Texturas se referencian por URI; generarlas antes con `texture` y pasar `--albedo` / `--normal`.

## Próximo

- Tiles paralelos (job pool)
- Import glTF (tinygltf C++ o parser Zig)
- Panel visual
