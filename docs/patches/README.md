# Parches

Dos correcciones sobre el código de `packages/tamila` (workspace Rust del editor).
Se generan como `diff -u` contra el árbol original del adjunto, para que se apliquen
con `patch -p1` o `git apply`.

## `indexing-big-o.patch` — `packaging/crates/fs/src/indexing.rs`

Aplicación del arreglo Big-O al índice de assets (el que produce el cambio de
`O(files · d²)` a `O(files · d · l²)` en el glob y quita una asignación por archivo y
pulsación en la búsqueda por nombre):

- `Entry { meta, name_lower }`: el nombre en minúsculas se precalcula al indexar, así
  que `find_by_name` ya no hace un `String` por archivo y por tecla.
- El glob compila el patrón una vez a segmentos y casa con memo de estados fallidos.
- Se añade el bloque `BIG O por frame:` del módulo.

**Nota**: el diff original usaba `gen` como nombre de campo, y el crate es
`edition = "2024"`, donde `gen` es **palabra reservada**. Renombrado a `marks` para que
compile; ver la entrada del log del 2026-12-24.

## `c-smoke-ruta-lib.patch` — `tests/c_smoke.rs`

El test localizaba `libtamila.a` subiendo dos niveles desde el ejecutable del test
(`target/<perfil>/deps/` → `target/<perfil>/`), suponiendo que el binario vive en
`deps/`. Cargo lo coloca en `target/<perfil>/build/<pkg>/<hash>/out/`, así que la ruta
deducida no existía y los 2 tests de humo fallaban.

Ahora se **busca** el directorio del perfil hacia arriba (el que contiene
`build/tamila-ffi`) y, si hace falta, se toma la `libtamila.a` más reciente de los
directorios de salida del build script. Resultado: 2/2 en verde.

## Verificación

```sh
export PATH=/workspace/.toolchain/rustdist/bin:$PATH
cd packages/tamila && cargo test --workspace     # 141 tests, 0 fallos
cargo build --release -p tamila-ffi              # libtamila.a
```