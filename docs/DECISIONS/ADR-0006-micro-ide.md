# ADR-0006 — Micro IDE integrado en TamilaEditor Lab

- **Estado:** Aceptado para diseño; implementación por fases.
- **Fecha:** 2026-12-30

## Contexto

TamilaEditor Lab ya dispone de shell visual, viewport, ShaderForge y paneles de escena. Goose y Build Orchestrator existen como crates, pero no forman parte del ciclo de vida del editor. Se necesita un editor de código pequeño para Goose con diagnósticos antes de conectar Outliner, Inspector y Timeline al modelo cargado.

## Decisión

1. El Micro IDE es un subsistema de TamilaEditor Lab, no un producto separado.
2. El lenguaje inicial es Goose de `aardappel/goose`; no se integra ACP ni agente externo.
3. `editor/ide/` posee estado de interacción y adaptadores del host.
4. `tools/goose-language` posee toolchain y cliente LSP Rust.
5. `tools/build-orchestrator` posee DAG y ejecución.
6. LSP/build se ejecutan en workers, nunca en render.
7. `platform/targets` es la fuente única de perfiles.
8. La futura frontera Zig/Rust usa ABI C versionada, handles opacos y buffers explícitos.
9. Code se integra en dock central; Problems/Build en dock inferior, sin retirar Viewport.

## Consecuencias

Se añade `editor/ide/` y documentación. UI no conoce JSON-RPC ni tipos internos Rust. La conexión runtime queda condicionada a tests del cliente LSP y contrato ABI. Cierre limpio, cancelación y reinicio controlado son requisitos.

## Alternativas descartadas

- IDE separado: duplica shell y estado.
- LSP en hilo UI: bloquea frames.
- Shell concatenado: problemas de quoting/seguridad.
- Perfiles duplicados en orquestador: divergencia con `platform/targets`.
- Rust directamente en widgets: acoplamiento de presentación y procesos.
