# HMF1 v1

Formato compilado solo para humanoides. La fuente sigue siendo glTF (HMF1 cuantiza, no se edita).
Props y escenario: GLB normal. Little-endian.

## Archivo
Header 64 B: magic `HMF1`, version u16, flags u16, chunk_count u32, dir_offset u32 (=64),
file_len u64, reservado u64, blake3 (bytes 64..fin). El hash detecta corrupción, no autoría.

Directorio, 32 B por chunk: id[4], codec u16 (0 raw, 1 zstd), flags u16, offset u64, len u64, raw_len u64.
Datos alineados a 64 B; chunks idénticos comparten offset.

## Chunks
- `SKEL`: count u32; por hueso: parent i32, inverse_bind f32[16], T f32[3], R f32[4], S f32[3], name_len u16, nombre.
  Los padres van antes que los hijos. Máximo 256.
- `MESH`: header 64 B (vertex_count, index_count, material, index_size u32; center, half f32[3];
  uv_min, uv_size f32[2]; relleno), vértices de 24 B, índices u16/u32.
- `MAT `: 64 B por material: base_color f32[4], metallic, roughness, emissive f32[3], alpha_cutoff,
  imágenes u32[5] (base, MR, normal, AO, emissive; MAX = ninguna), alpha_mode u8, double_sided u8, unlit u8.
- `MORF`: sigue a su MESH. target_count u32; por target: name_len u16, nombre, delta_count u32, scale f32;
  por delta 14 B: vértice u32, posición snorm16[3] * scale, normal snorm8[3] (rango ±2), relleno u8.
- `COLR` (opcional): sigue a su MESH (tras MORF si existe); `flags` = versión (1 = RGBA8 lineal),
  4 B por vértice. Un lector que no lo conozca lo ignora; por eso el contenedor sigue en v1.
- `TEX `: bytes originales; flags 1 PNG, 2 JPEG, 3 KTX2 (color ETC1S q128; normales UASTC RDO 1.0; con mipmaps). El orden es el índice de imagen.

- `ANIM`: uno por animación; ver `src/anim.rs`.
- `GRUP`: nombres de mesh (u16 + texto); el `flags` de cada MESH indica su grupo.

## Conversión inversa
`hmf unpack` genera glTF/GLB. No se recupera: precisión cuantizada, nodos que no son huesos,
morphs animados, cubic spline, samplers, UV1. `COLOR_0` se guarda a 8 bits por canal. KTX2 se decodifica a PNG.

## Vértice
pos snorm16x4 (w = signo tangente) | normal+tangente oct snorm8x4 | uv unorm16x2 | joints u8x4 | weights unorm8x4

## Pendiente
mapeo a rig humanoide canónico, meshopt/LOD, firma.

## Lector Zig
`zig/hmf.zig` (Zig 0.17.1): `load()`, `skinMatrices()`. Pruebas: `zig test hmf.zig`.
KTX2 se entrega sin transcodificar.

## Transcodificador
`zig build test` (en `zig/`). `ktx2.zig` envuelve Basis Universal v1_60 (Apache-2.0, en `vendor/`).

## Ubicación
- Lector Zig: engine/zigine/work/src/asset/hmf/ (el editor lo usa vía `zigine.hmf`)
- `hmf pack|unpack|info`: tools/hmf/ (unpack de KTX2 requiere el binario `basisu` en PATH)

## Pelo (hebras)
`hebras ... --glb` y luego `hmf pack`. El pelo cuelga del hueso de cabeza (VRM 1.0 o joint `head`/`cabeza`;
sin origen se crea). HMF no conserva muelles, anisotropía ni `SF_hair_groom`: el groom canónico es el `.hbg`.
El editor y el visor HMF todavía no pintan `COLR`.
