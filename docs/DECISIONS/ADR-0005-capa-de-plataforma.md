# ADR-0005 — Capa de plataforma: perfiles, ABI y publicación

- **Fecha**: 2026-12-29
- **Estado**: aceptada

## Contexto

El proyecto publica el protocolo de serialización en varias plataformas, y esa
publicación necesita una capa de construcción: una descripción por target, una
detección de toolchain que no mienta, una puerta de calidad sobre el árbol y un
generador de artefactos con su manifiesto.

La primera implementación de esa capa se hizo **dentro del clon de Kati**, el
repositorio del protocolo. Eso dejaba la utilidad de construcción dentro de la
herramienta que describe, y fuera del proyecto que la consume: el editor la
necesita para publicar sus binarios, y el core del protocolo no la necesita
para nada.

## Alternativas descartadas

- **Dejarla en el clon de Kati**: la herramienta de serialización quedaría
  dueña de una capa de construcción de la que no depende, y el editor
  tendría que duplicarla o depender de un repositorio ajeno.
- **Metodla en `core/`**: `core/` es la autoridad de estado (escena, schema,
  render, física, audio, vm, wasm, assets, mcp). La capa de plataforma es una
  capa de **host**: usa la biblioteca estándar y no toca el estado.
- **Metodla entera en `tools/`**: `tools/` es el sitio de las utilidades del
  editor (VCS, goose-language, shader_editor, formateadores, escáneres). La
  publicación de binarios por plataforma es otra cosa: es de la plataforma.

## Decisión

**La capa de plataforma vive en `platform/`** y la **puerta de calidad en
`tools/kati-scan/`**:

    platform/    perfiles de target, ABI de construcción, contrato compartido,
                 generador de publicación, política de la puerta, glue de build
    tools/kati-scan/   la puerta de calidad (dos pasadas)

El motivo de partirla así es la estructura del proyecto: la estructura declara
`platform/` como "compilación, builds, target/binarios para plataforma" y
`tools/` como "herramientas y utilidades del editor (… y escáneres)". La
puerta es un escáner; el resto es de plataforma.

El core del protocolo (`third_party/kati/`) no se modifica salvo el parche
mínimo que ya tenía y el de los pasos `lib`/`cli`, que hacen falta para
publicar la librería y la CLI por separado.

### La política es la única fuente de las exclusiones

La pasada nativa tenía sus exclusiones escritas en el código y la política
tenía una lista que nadie leía. Eso hace que la puerta describa un árbol que
no escaneó. Ahora **las dos pasadas leen la misma política** y coinciden en
los patrones: `X/**` cubre X y lo que hay bajo X, `*` no cruza un `/` y
`**` sí.

### El entorno lo inyecta el llamante

La ABI de construcción no lee el entorno del proceso: el llamante le pasa las
variables que conoce. Un host embebido puede no tener entorno, y atar la
biblioteca al sistema operativo impediría usarla desde el editor. El
consecuencia práctica es que hay **dos** caminos de detección de toolchain —
las herramientas leen `std.process.Init.environ_map` y la ABI recibe el del
llamante— con la **misma** política: fail closed, con motivo.

### Toda cadena cruza en un buffer del llamante

La ABI entrega estructuras de tamaño fijo con cadenas terminadas en NUL, no
punteros a memoria de la biblioteca. Nada queda vivo después de la llamada.

## Consecuencias

- El editor puede consumir la capa desde C++ y desde Rust sin depender de
  Zig: la cabecera C es el contrato.
- El orquestador de builds (`tools/build-orchestrator`) puede leer los
  perfiles con `serde_json` y planear por `family`.
- Los perfiles del protocolo y los del editor son el mismo formato
  (`kati-target/1`); un target nuevo no obliga a tocar código.

## Condición que revisaría esta decisión

- El editor publica su propio core por plataforma: entonces los perfiles
  describen dos productos y habrá que decidir si `platform/` gana una
  dimensión de producto o si cada producto lleva sus perfiles.
- La puerta pasa a ejecutarse por commit en CI: entonces la exclusión del
  árbol de trabajo tendrá que distinguir el código del editor del material
  generado, y la política habrá que crecer sin volverse ambigua.
