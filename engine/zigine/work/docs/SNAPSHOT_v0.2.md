# SNAPSHOT_v0.2 – Unificación MCP-Material + Core Zigine

**Fecha:** 2026-10-15  
**Base:** SNAPSHOT_v0.1 + zigine 0.16.0 core

## Qué se unificó

1. **Árbol único** `artifacts/zigine/` = core Zigine + módulo `src/gen/`.
2. **`zigine.gen`** exportado desde `src/zigine.zig`.
3. **Trait OOP** `GeneratorNodeTrait` usando `core.oop.DefineTrait` / `implStruct`.
4. **CLI** `zig build gen -- texture ...` → binario `zigine-gen`.
5. **Tests** en `tests/all_tests.zig` + tests embebidos en el módulo gen.
6. FastNoiseLite vive en `src/gen/noise/fastnoise.zig`.

## Cómo validar

```bash
cd zigine
zig build test
zig build gen -- texture --size 256 --seed 42 --out ./out/textures
```

## API de uso desde código

```zig
const zigine = @import("zigine");

var result = try zigine.gen.generateTexture(allocator, .{ .width = 256, .seed = 42 });
defer result.deinit();

var node = zigine.gen.mod.TextureGeneratorNode{};
defer node.deinit();
const iface = zigine.gen.mod.toGeneratorNode(&node);
var ctx = zigine.gen.GenerateContext{ .allocator = allocator, .width = 128, .seed = 1 };
try iface.call("generate", .{&ctx});
```

## Próximo hito

- Heightmap → mesh en `src/gen/mesh/`
- Job pool para generación paralela de tiles
- Export glTF stub
- Panel visual en editor
