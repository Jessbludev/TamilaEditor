# Bitácora — sesión 2026-10-19 (migración 0.16 → 0.17)

Skill: `aaa-3d-engineer`. Ledger canónico: `docs/eng/`.
Esta bitácora es el registro cronológico de la sesión, se vuelca a `docs/eng/LOG/2026-10.md` al cerrar.

## Baseline medido antes de tocar nada

```
zig 0.16.0  zig build test --summary all  ->  49/49 PASS  (27 engine + 22 gen)  11 s
zig 0.17.0  zig build test                ->  1 error de build (b.args / install_path)
```

Primer intento con 0.17 rompe por cambios de API:
1. `b.args` eliminado → `Run.addPassthruArgs()`
2. `b.install_path` eliminado → reemplazado por literal `"zig-out/..."` (el paso `shaders` es opcional y no se invoca en `zig build test`)
3. `[N]T{val} ** N` ya no parsea → `@splat(val)` para arrays, `@memset` para el resto
4. `@typeInfo(T).@"enum".fields` renombrado (TBD)
5. `std.hash.crc.Crc32` movido (TBD)
6. `@typeInfo(Methods).@"struct".decls` renombrado (TBD)

## Hipótesis ordenadas por ROI

| # | Hipótesis | Coste | Resultado esperado |
|---|---|---|---|
| H1 | Fix build.zig (b.args, install_path) | 5 min | build avanza a compilar |
| H2 | Fix `** ` whitespace en 6 archivos | 10 min | 5 errores menos |
| H3 | Migrar `@typeInfo(...).@"enum".fields` (gen/) | 5 min | 4 errores menos en fastnoise |
| H4 | Migrar `std.hash.crc.Crc32` | 3 min | 1 error menos en generator |
| H5 | Migrar `@typeInfo(...).@"struct".decls` (extend.zig) | 5 min | 1 error menos en OOP |
| H6 | Migrar `@splat(0)` para arrays en backend.zig | 3 min | 1 error menos |
| H7 | Migrar pool.zig (cambios restantes) | 15 min | pool operativo |
| H8 | Validar todo: `zig build test` verde | 5 min | 49/49 PASS en 0.17 |

## Alcance (qué sí toco, qué no)

**Sí (código Zig del engine):**
- `work/build.zig` — build script
- `work/src/zigine.zig` — root module
- `work/src/core/*` — OOP, Nullable, Sealed, Extend, Class, memory, result, log, string
- `work/src/math/*` — Vec, Mat, Quat, AABB, Color, Transform
- `work/src/job/*` — ThreadPool con work-stealing, Counter, Job
- `work/src/render/*` — backend, device, swapchain, pipeline, buffer, image, frame_graph, renderer, shader, vma
- `work/src/scene/*` — scene, node, camera, mesh, transform
- `work/src/asset/*` — vfs, pipeline, image_loader, mesh_loader (código Zig; los `.cpp` quedan intactos)
- `work/src/gen/*` — texture, mesh, noise, export, import (código Zig)
- `work/src/platform/*` — window, input, events
- `work/src/editor/*` — ui, inspector
- `work/tests/all_tests.zig` — suite engine
- `work/work/src/gen_test_root.zig` — suite gen
- `work/tools/gen_main.zig` — CLI

**No (fuera de alcance explícito):**
- `tools/aurellia-viewer/**` — visualizador C++
- `viewer/**` — viewer C
- `cpp/utils/**` — wrappers stb_image, tinyobjloader
- `cpp/drivers/**` — drivers C++ (Vulkan, SDL3, VFS, VMA)
- `assets/normalized/**` — scripts Python de normalización
- `assets/images_reference/**` — imágenes de referencia
- Modelos base `.glb` — no incluidos en este zip

## Decisiones de diseño durante la migración

- `b.install_path` → literal `"zig-out"`: el paso `shaders` es opt-in y solo se
  invoca con `zig build shaders`; nunca en `test`/`build`/`run`.
- `@splat(val)` reemplaza `[N]T{val} ** N` en todos los casos donde el valor
  es un scalar. Para strings repetidos (`"a" ** 600`), `@memset` sobre un
  buffer stack-local.
