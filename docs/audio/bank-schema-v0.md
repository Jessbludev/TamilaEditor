# Schema v0 del banco de audio — CONTRATO CONGELADO (M0)

Estado: **congelado** el 2026-12-27. Este documento es el contrato entre el motor de
audio y el formato `.pbr`. La versión legible por máquina es
`core/audio/bank/schema.zig`; los vectores de prueba binarios están en
`fx/bank-v0.pbr` con su hash Blake3.

Cambiar cualquier cosa de aquí (ids de sección, anchos de registro, orden, invariantes)
obliga a **subir `META.schema_version`** y a **rebakear** todos los bancos. El banco es un
artefacto compilado: no hay migración campo a campo.

## 1. Contenedor (layout v2 del formato)

```text
HEADER   "PBR\x01" (4) | FLAGS u8 (bit 5 = has-sections) | SCHEMA_HASH u64 LE
         | PAYLOAD_LEN varint (LEB128) | relleno cero hasta 64 bytes
PAYLOAD  SECTION_COUNT u32 LE | directorio (40 B por sección) | payloads alineados
```

Entrada del directorio (40 B, little endian):

| Campo | Bytes | Significado |
|---|---:|---|
| KIND | 4 | etiqueta opaca; **propiedad del schema de audio** |
| RECORD_SIZE | 4 | 0 = blob opaco; > 0 = array de registros de ancho fijo |
| OFFSET | 8 | offset absoluto del payload, desde el inicio del fichero |
| SIZE | 8 | tamaño del payload en bytes |
| COUNT | 8 | número de registros (1 si es blob) |
| ALIGN | 4 | alineación exigida (potencia de dos, ≤ 64) |
| CRC32C | 4 | CRC32C del payload de la sección |

**Decisiones congeladas en M0:**

- `SCHEMA_HASH = 0` en el banco de audio v0. El hash del formato es **provisional** (FNV-1a, y el
  propio repo dice que no es el contrato v1); la versión del schema de audio vive en
  `META.schema_version`. Cuando el hash del formato se congele, será otro ADR.
- **Las seis secciones están siempre presentes**, en este orden, aunque su COUNT sea 0:
  `meta, graph, events, automation, decision, sample_refs`. El lector puede exigir su presencia.
- **El buffer del caller debe estar alineado a 8 bytes** (o 64): el acceso a los registros es tipado
  y sin copia. Un buffer desalignado se rechaza con `UnalignedBuffer`; nunca se hace un cast inseguro.
- Secciones desconocidas: **se saltan** (compatibilidad hacia adelante).

## 2. Secciones y registros

| Sección | KIND | Registro | Bytes | Alineación |
|---|---:|---|---:|---:|
| META | 1 | `Meta` | 40 | 8 |
| GRAPH | 2 | `GraphNode` | 32 | 8 |
| EVENTS | 3 | `Event` | 24 | 8 |
| AUTOMATION | 4 | `Breakpoint` | 16 | 8 |
| DECISION | 5 | `DecisionRow` | 12 | 4 |
| SAMPLE_REFS | 6 | `SampleRef` | 24 | 8 |

```text
Meta        40 B: schema_version u32 | sample_rate u32 | seed u64 | loop_start i64
                  | loop_end i64 | node_count u32 | flags u32
GraphNode   32 B: id u32 | kind u32 | input u32 | pad u32 | freq f32 | cutoff f32 | q f32 | gain f32
Event       24 B: frame i64 | node u32 | param u32 | value f32 | kind u32
Breakpoint  16 B: frame i64 | value f32 | interp u32
DecisionRow 12 B: next u32 | weight_cum u32 | payload u32
SampleRef   24 B: sample_id u32 | flags u32 | offset u64 | length u32 | pad u32
```

Los nombres no van en el banco: en runtime todo es `u32`. Los ids de nodo son **densos**
(`0..n-1` en orden).

## 3. Las cinco invariantes (validadas en carga, fail-closed)

1. **Estructura** — offset + size dentro del fichero; secciones sin solape; alineación respetada;
   `count × record_size == size` (sin basura trailing); CRC32C de cada sección correcto.
2. **Monotonía** — `EVENTS` y `AUTOMATION` ordenados por `frame` no decreciente.
3. **Referencias** — todo `node` de un evento y todo `input` del grafo existen.
4. **Grafo acíclico** — la cadena de entradas no cicla.
5. **Aritmética entera** — `weight_cum` monotónico sin overflow.

Un banco que falla cualquiera se **rechaza en carga** con un código específico. Nunca se "repara" en
runtime: el runtime es el proceso del juego, no una herramienta de recuperación.

## 4. Vectores de prueba (M0)

`fx/bank-v0.pbr` — banco canónico, 544 bytes:

```
FIXTURE  bank_v0  a1b7ce7866c252bd32a8e69d653419c6bcb05f244338e4d0ff7e5f3b27751c92  bytes=544
```

Contiene: META (sample_rate 48000, seed 0xfeed_face), 2 nodos, 2 eventos, 2 puntos de
automatización, 2 filas de decisión y 1 referencia de muestra.

El hash está en `fx/golden.blake3` y lo calculan **dos implementaciones independientes**: el motor
(`std.crypto.hash.Blake3` de Zig) y python (`blake3`). El gate `tools/verify_m0.py` reimplementa
el layout completo en python (cabecera, directorio, CRC32C, invariantes) y compara: si el motor y
python coinciden, el error no es del motor.

## 5. Qué desbloquea

- **M1** (format core): el contrato ya está; la sección cruda tipada que el banco usa es exactamente
  la capacidad que falta en la librería.
- **M3 (hecho)**: el escritor temporal se retiró; `bank/writer.zig` usa las secciones de Kati y
  reproduce el golden byte a byte (544 bytes, CRC32C `0xf509217e`). El lector usa el parser de Kati.

## 6. Reglas de carga y transporte

- El banco es el formato de transporte entre authoring y runtime: los registros se escriben tal
  cual y se leen como spans. Requisitos: little endian y buffer alineado a 8.
- Más estricto que v0 inicial (los bytes no cambian): `input < id`, fuente sin entrada, filtro y
  ganancia con entrada, `node_count` igual al número de nodos, floats finitos, frames de evento
  no negativos, `param` y `kind` en 0..2.
- `Runtime.loadBank` no copia los eventos: el buffer vive hasta que `adopted()` sea true tras la
  siguiente carga. Los frames son relativos al primer bloque de esa versión.
- Aún sin consumidor en el runtime: `automation`, `decision`, `sample_refs`, loop. Sin sección PCM.

## 7. Bake desde Lua

`zig build audio-bake && zig-out/bin/tamila-bake script.lua banco.pbr`. La API del script está
documentada en la cabecera de `tools/audio_bake/bake.zig`.

## 8. Escuchar un banco

`zig build audio-play && zig-out/bin/tamila-play banco.pbr [segundos]` (2 s por defecto), por el
dispositivo por defecto del sistema. El banco no tiene duracion propia, por eso se indica.
