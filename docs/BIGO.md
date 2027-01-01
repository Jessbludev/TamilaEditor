# BIG O — TamilaEditor Lab

Registro de cambios de complejidad por versión. La convención (cabecera de módulo,
línea por función, formato de tabla) está en `.skills/tamila-bigo/references/conventions.md`.

En la columna **Ahora**, un guion (—) significa "sin cambio todavía": el Big-O actual es
el de la columna **Antes**. En cuanto se aplica una transformación, la fila pasa a
describir el Big-O nuevo **y** cómo se consigue.

## v0.1 — Línea base (2026-12-22)

Barrido inicial sobre `packages/tamila` (Rust) y `ShaderForge` (C++).

| Operación | Antes | Ahora |
|---|---|---|
| Acierto de caché LRU (`ChunkCache::get`) | O(L) por acierto | — |
| Glob de assets (`TreeIndex::glob`) | O(files · d²) en el peor caso | — |
| Búsqueda por nombre (`TreeIndex::find_by_name`) | O(files) + 1 alloc por archivo | — |
| Lectura de datagrama (`UdpSocket::recv`) | O(payload) + 1 alloc por datagrama | — |
| Shading por fragmento (clustered) | O(K), K ≤ 32 | O(K) |
| Asignación luz→cluster | O(L · C̄), C̄ ≈ 1–4 | O(L · C̄) |
| Simulación de partículas | O(N) | O(N) |
| Kill de partícula | O(1) swap-remove | O(1) |
| Export de era a GLB | O(V+I+M) bytes | O(V+I+M) |
| Compilación del grafo de shaders | O(N+E) | O(N+E) |

### Pendiente de cerrar en esta versión

- `ChunkCache::get`: O(L) → O(1) con lista doblemente enlazada + índice hash.
- `TreeIndex::glob`: O(files·d²) → O(files·d) compilando el patrón una vez.
- `TreeIndex::find_by_name`: eliminar la asignación por archivo.

## v0.2 — Bus de eventos y ventana de comunicación (2026-12-24)

| Operación | Antes | Ahora |
|---|---|---|
| Publicación de evento (`Bus.post`) | — | **O(1)**: ring SPSC, sin locks ni malloc |
| Consumo por frame (`Bus.drain`) | — | **O(k)**, k = eventos acumulados |
| Baja de entidad (`HandleTable.destroy`) | — | **O(1)**: free-list + generación |
| Alta de entidad (`HandleTable.create`) | — | **O(1)**: free-list |
| Referencia a entidad entre módulos | puntero crudo (corrupción silenciosa) | **O(1)**: handle (índice + generación) — un handle obsoleto se detecta |
| Payload entre el engine y un módulo Goose | — | **plano y de tamaño fijo** (regla de Goose: sin referencias a ninguna profundidad) |
| Suscripción / baja de suscriptor | — | **O(1)** / **O(s)** al compactar |

Motivo: es el canal único entre core, editor y módulos Goose (ADR-0001, ADR-0002), y el
que hace innecesario cualquier ajuste de punteros a mano entre procesos.

## v0.3 — Editor ShaderForge nativo y compilación desacoplada

| Operación | Antes | Ahora |
|---|---|---|
| Orden topológico del grafo shader | O(N·E), hasta 64 nodos / 192 enlaces | **O(N+E)**: Kahn con lista de adyacencia plana y cola fija |
| Generación GLSL en panel | O(N·E+S) por frame | **O(N+E+S)** sólo en worker al solicitar compile; S = bytes emitidos |
| Trabajo del panel por frame | Generaba shader completo aunque no cambiara | **O(Nv)**, Nv ≤ 64; código cacheado y compilación fuera del frame |
| Sondeo UI/worker | — | **O(1)** con `tryLock`; frame nunca espera por worker |
| Guardado de grafo y shader | — | O(N+E+S) sólo por acción, buffers de tamaño fijo |

Presupuesto de referencia: 60 fps (16,67 ms). Validado el 2026-12-29: `zig build` correcto y `zig build test` con 4/4 tests. Captura UI comprobada bajo Xvfb. No se reportan p50/p99 ni telemetría; la medición en hardware objetivo sigue pendiente.

## v0.4 — Capa de plataforma y puerta de calidad (2026-12-29)

| Operación | Antes | Ahora |
|---|---|---|
| Barrido del árbol en la puerta | O(N) sobre todo el repositorio, con las exclusiones escritas en el código | **O(N_pruned)**: los directorios excluidos se podan y no se abren; la política decide, no el código |
| Lectura de un fichero en la puerta | O(1) lectura completa en memoria | **O(B)** con B = bytes del fichero y tope de 4 MiB: los binarios se detectan por el byte NUL y se saltan sin decodificar |
| Carga de los perfiles de target | — | **O(n log n)**: el orden es determinista por id y el manifiesto sale igual en cada publicación |
| Sonda de toolchain | — | **O(P)** con P = entradas de PATH × probes: sólo se busca en PATH y en la variable del SDK con licencia; no se ejecuta nada |
| Consulta de targets por la ABI C | — | **O(n)** por consulta, con O(n) en la carga del catálogo; cold path |
| Publicación de un target | — | **O(A)** con A = bytes de los artefactos: el SHA-256 es lineal y se hace una vez por artefacto |
| Empaquetado del target | — | **O(A)**: tar con mtime fijo y gzip determinista; los mismos artefactos producen el mismo archivo |

Ninguna de estas operaciones está en un hot path: la puerta y el generador se
ejecutan una vez por publicación. La tabla está para que el coste no se
desconozca, no para justificar más trabajo.

## v0.5 — Paneles de escena con datos del modelo (2026-12-30)

| Operación | Antes | Ahora |
|---|---|---|
| Panel Material (`drawMaterial`) | O(1), texto fijo | **O(M)** por frame visible, M = materiales; muestra cuatro componentes por material |
| Panel Rig (`drawRig`) | O(1), texto fijo | **O(A + S)** por frame visible, A = clips y S = bytes totales de sus nombres |

La medición de tiempo por panel queda pendiente: no se recopiló telemetría y Zig no está
instalado en el entorno que aplicó el cambio.

## v0.6 — Runtime de audio y bake Lua (2026-12-31)

| Operación | Antes | Ahora |
|---|---|---|
| Render del grafo (`Graph.render`) | — | **O(N·Q)** con N ≤ 8 nodos y Q = 128 muestras; buffers en línea y cero asignaciones en el callback |
| Render con eventos (`Runtime.render`) | — | **O(N·Q + K)**, K = comandos SPSC + eventos aplicados; cursores monotónicos y eventos en la muestra exacta |
| Push/pop SPSC | — | **O(1)** por comando; capacidad fija de 1.024, drain O(K) |
| Consulta de automatización (`Curve.valueAt`) | — | **O(1) amortizado por muestra**; cada punto se visita como máximo una vez mientras avanza el cursor |
| Carga de banco (`Bank.load`) | — | **O(S² + bytes + E + A + G + D)**, S ≤ 64 secciones; validación zero-copy sin asignaciones |
| Bake Lua → PBR | — | **O(script + E log E + bytes)**, orden estable; E ≤ 65.536, memoria Lua ≤ 32 MiB y 50 M instrucciones |

La marca de los eventos del banco sí determina la muestra exacta. Los comandos SPSC se
consumen en FIFO al inicio del quantum que drena la cola; `Command.frame` es metadato y no
agenda su aplicación dentro del bloque.

El quantum de 128 muestras dura 2,67 ms a 48 kHz. Aunque el trabajo está acotado por
banco (65.536 eventos) y por ring (1.024 comandos), el parche no fija un máximo K por
quantum: un banco puede concentrar eventos en una sola muestra. No hay p50/p99 en hardware
objetivo; no se afirma que el peor caso cumpla la fecha límite del callback. `zig build test`
y `zig build audio-bake` pasaron en sandbox. La verificación final de `./verify.sh` también
pasó, incluida la compilación de la UI, tras instalar las dependencias de desarrollo GLFW y
Wayland; Goose no está instalado y su smoke test se omitió.

## Por qué existe este registro

El coste de un hot path que no está anotado es un coste que nadie optimiza a tiempo.
Este archivo es la lista corta de lo que se sabe que cuesta; el detalle por función vive
en la cabecera de cada módulo.
