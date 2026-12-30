# TamilaEditor Lab — Micro IDE: arquitectura y responsabilidades

**Estado:** diseño y estructura base. Los servicios Goose LSP y Build Orchestrator todavía no están conectados al ciclo de vida Zig.

## 1. Objetivo

El Micro IDE es un subsistema de TamilaEditor Lab para editar código Goose (`aardappel/goose`), recibir diagnósticos del LSP oficial y solicitar builds mediante el orquestador existente. No es un producto separado, no integra ACP ni un agente externo y no reemplaza el editor visual.

Primer alcance: workspace, documentos Goose, edición/guardado, diagnósticos LSP, planificación/ejecución de builds y selección de target. Fuera de alcance inicial: depuración paso a paso, terminal interactiva, marketplace, refactorizaciones semánticas y soporte multilenguaje general.

## 2. Invariantes

1. UI y lógica de procesos permanecen separadas.
2. El hilo de render nunca inicia procesos, lee streams ni espera LSP/build.
3. El servidor es el oficial `goose lsp`; Tamila implementa el cliente.
4. Transporte LSP: JSON-RPC 2.0 con framing `Content-Length`, límites de tamaño y validación.
5. Los procesos se ejecutan con programa y argumentos separados, nunca con shell concatenado.
6. `platform/targets` es la única fuente de verdad para perfiles y targets.
7. Estado y errores son explícitos; no declarar éxito sin validar artefactos.
8. La ABI Zig/Rust futura será versionada, con handles opacos y buffers explícitos.
9. No se añade telemetría implícita ni logging persistente.
10. El runtime Goose del host debe ser compatible con la versión/hash de la toolchain.

## 3. Jerarquía

```text
TamilaEditor Lab
├── editor/                         # Shell Zig + UI ImGui
│   ├── main.zig                    # ciclo de vida y frame loop
│   ├── panels.zig                  # composición de docks
│   └── ide/                        # host visual/estado del Micro IDE
│       ├── mod.zig                 # fachada del subsistema
│       ├── workspace.zig           # raíz, URI y documentos abiertos
│       ├── document.zig            # texto, versión, dirty/save
│       ├── diagnostics.zig         # severidad, código, rangos
│       ├── lsp_client.zig          # comandos LSP de alto nivel
│       ├── lsp_worker.zig          # proceso, transporte y colas
│       ├── build_state.zig         # estado de build y artefactos
│       └── README.md               # contrato de integración
├── tools/
│   ├── goose-language/             # toolchain y cliente LSP Rust
│   ├── build-orchestrator/         # DAG, plan y ejecución
│   └── tool-api/                   # contratos compartidos
├── platform/
│   ├── targets/                    # perfiles canónicos
│   ├── sdk/                        # ABI de plataforma
│   └── release/                    # validación y empaquetado
└── docs/                           # arquitectura, ADR y plan
```

## 4. Propiedad y responsabilidades

| Módulo | Responsabilidad | No debe hacer |
|---|---|---|
| `editor/main.zig` | Inicializar y cerrar subsistemas; frame loop | Esperar procesos o LSP |
| `editor/panels.zig` | Dibujar docks y emitir acciones | Poseer streams o ejecutar builds |
| `workspace.zig` | Raíz, rutas canónicas, URI y documentos | Ejecutar Goose |
| `document.zig` | Buffer, versión monotónica, dirty/save/snapshot | Parsear JSON-RPC |
| `diagnostics.zig` | Normalizar diagnósticos y rangos | Consultar servidor |
| `lsp_client.zig` | API de alto nivel y correlación lógica | I/O bloqueante |
| `lsp_worker.zig` | Lifecycle, streams, colas, timeouts y reinicio | Dibujar UI |
| `tools/goose-language` | Descubrimiento, check, emit C, proceso LSP y protocolo | Conocer ImGui |
| `tools/build-orchestrator` | Validar DAG, planificar, ejecutar, validar outputs | Duplicar perfiles |
| `platform/targets` | Declarar triple, toolchain, features y artefactos | Mantener estado de UI |
| `platform/release` | Validar/empaquetar artefactos | Editar documentos |

## 5. Distribución visual

La captura de referencia conserva Outliner/Assets a la izquierda, Viewport en el centro, Inspector a la derecha y Timeline/Curves/Audio/Console/Profiler/Tools abajo.

El Micro IDE se añade como modo `Code` en el dock central, conmutado desde Tools o una pestaña Code; no elimina el Viewport. El dock inferior incorpora `Problems` y `Build`. El layout debe permitir mantener Viewport visible y ajustar los docks.

```text
┌─────────────┬─────────────────────────────────────┬─────────────┐
│ Outliner    │ Viewport | Code | ShaderForge       │ Inspector   │
│ Assets      │                                     │ Transform   │
│             │ Code: tabs, editor, line numbers    │ Material    │
│             │       markers de diagnóstico        │ Rig         │
├─────────────┴─────────────────────────────────────┴─────────────┤
│ Timeline | Curves | Audio | Problems | Build | Console | Tools │
└────────────────────────────────────────────────────────────────┘
```

La lógica de documentos no dependerá del widget de texto elegido. Puede usarse un widget ImGui existente o uno mínimo propio.

## 6. Contrato de documento

Cada documento contiene URI `file://` canónica, ruta dentro del workspace, `language_id = "goose"`, texto UTF-8, versión monotónica, estado `clean | dirty | saving | error` y snapshot LSP.

- Abrir: cargar texto, iniciar versión y emitir `textDocument/didOpen`.
- Editar: cambiar buffer, incrementar versión y emitir `didChange`.
- Guardar: escritura atómica, independiente del LSP.
- Cerrar: `didClose`, retirar diagnósticos y liberar estado.

Primera versión: sincronización full-text. La sincronización incremental requiere tests de rangos UTF-16.

## 7. Diagnósticos

Normalizar URI, versión, rango LSP (línea/columna UTF-16), severidad, código, fuente, mensaje e información relacionada. La UI muestra marcadores en el editor, contador por archivo y lista `Problems` con navegación al rango.

Estados LSP: `starting | ready | degraded | stopped | failed`. No convertir UTF-16 a índices UTF-8 sin una función probada. Descartar diagnósticos de versiones antiguas cuando el servidor indique versión.

## 8. Ciclo de vida LSP previsto

```text
IDE init -> discover Goose/version -> start worker -> spawn `goose lsp`
 -> initialize(rootUri/capabilities) -> initialized
 -> didOpen/didChange/didClose <-> publishDiagnostics/responses
IDE shutdown -> stop edits -> didClose documents -> shutdown -> exit
 -> close stdin -> wait with timeout -> kill fallback -> join worker
```

Un único worker posee `Child`, stdin y stdout; un solo lector procesa stdout. IDs correlacionan requests/responses; notifications no llevan ID. La UI publica comandos y consume eventos sin bloquear.

## 9. Build Orchestrator previsto

1. UI emite `BuildRequest { target, profile, workspace, entry }`.
2. Host valida workspace/target.
3. El perfil se lee desde `platform/targets/<target>.json`.
4. Se crea DAG: validación Goose, generación C si procede, compile, link, package y validación de artefactos.
5. Worker ejecuta el plan y emite eventos de estado/salida.
6. UI muestra progreso, fallos y artefactos.

Estados: `idle`, `planning`, `queued`, `running`, `succeeded`, `failed`, `cancel_requested`, `cancelled`. Un paso declara ID, programa, args, cwd, deps, target y outputs. El fallo detiene dependientes. La cancelación debe terminar el proceso hijo o informar que no pudo hacerlo; nunca fingir éxito.

## 10. Frontera Zig/Rust futura

La UI no consume tipos Rust ni `serde_json::Value`. La ABI C prevista usa `abi_version`, `struct_size`, handles opacos, enteros de ancho fijo y buffers con capacidad/longitud.

Operaciones conceptuales: `tamila_ide_create`, `tamila_ide_open_document`, `tamila_ide_apply_edit`, `tamila_ide_save_document`, `tamila_ide_poll_event`, `tamila_ide_request_build`, `tamila_ide_cancel_build`, `tamila_ide_destroy`.

Esta lista no es API implementada. Ownership, lifetime, sincronización, códigos de error y compatibilidad deben quedar especificados antes de conectar.

## 11. Fases

- **A — estructura/contratos (este cambio):** documentación y módulos base; sin conexión runtime.
- **B — LSP host:** worker, framing, lifecycle, colas y tests.
- **C — documentos/UI:** tabs, edición, guardado, diagnósticos y navegación.
- **D — build:** consumir perfiles, ejecutar DAG en worker, cancelación y outputs.
- **E — ABI:** fijar handles, eventos, ownership y pruebas Zig/Rust.
- **F — validación:** ejecutar binario y capturar Code/Problems/Build y layout combinado.

## 12. Criterios de aceptación

- Abrir/editar/guardar/cerrar `.goose` sin pérdida de texto.
- Diagnóstico visible y navegación correcta.
- Ningún I/O LSP/build bloquea render.
- Documentos con versiones y diagnósticos aislados.
- Target no soportado se rechaza antes de ejecutar.
- Fallo detiene dependientes y conserva diagnóstico.
- Build exitoso exige artefactos validados.
- Cierre no deja workers/procesos huérfanos.
- ABI probada en tamaños, versiones, buffers y ownership.

## 13. Estado real

Ya existen crates `tamila-goose` y `tamila-build`. Esta especificación no afirma que estén conectados a Zig ni que exista un editor de texto funcional. El cliente LSP existente debe revisarse y probarse antes de declararlo robusto. No generar capturas nuevas hasta ejecutar el binario real.


## Inspección y avance de ejecución

Los hallazgos de la revisión del cliente LSP y del Build Orchestrator, junto con los límites de esta fase, están registrados en [`INSPECTION-2026-12-30.md`](INSPECTION-2026-12-30.md). La corrección de preservación de notificaciones no convierte el cliente síncrono en un worker seguro para UI; la frontera y el supervisor multihilo siguen pendientes.
