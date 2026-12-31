# Micro IDE — Fase B: límites de ejecución y contrato de frontera

**Estado:** contratos de worker y ABI draft añadidos; servicios aún no conectados al ciclo de vida del shell.

## Goose LSP

`tools/goose-language/src/worker.rs` fija el contrato de comunicación asíncrona:
- comandos bounded: Open, Change, Close y Stop;
- eventos: State, Diagnostics, ServerMessage, Error y Exited;
- `try_send` para contrapresión explícita;
- drenaje no bloqueante con presupuesto por frame;
- configuración de workspace, ejecutable, capacidades de colas y timeout de apagado.

El proceso y los pipes deben pertenecer al worker. La UI no debe leer stdout, escribir stdin ni esperar una respuesta LSP. `GooseLsp` incorpora limpieza defensiva en Drop para evitar procesos huérfanos si no hubo cierre limpio.

**Importante:** el contrato de worker está definido, pero el hilo supervisor que conecta comandos, transporte JSON-RPC y eventos todavía debe implementarse y probarse. El cliente LSP síncrono existente no se debe llamar desde `drawFrame`.

## Build Orchestrator

`tools/build-orchestrator` sigue siendo la autoridad para validar DAG y ejecutar pasos. La capa de host deberá invocarlo desde un worker separado y convertir cada paso en eventos de progreso. No se debe ejecutar `BuildGraph::execute` desde el hilo UI: su API actual usa `Command::output()` y es bloqueante. Cancelación cooperativa y progreso por paso requieren una API de ejecución incremental antes de declararse disponibles.

## ABI

`tools/tool-api/include/tamila_ide_bridge.h` establece el borrador ABI v1:
- handles opacos;
- `struct_size` y `abi_version`;
- códigos de estado estables;
- buffers y longitud propiedad del llamador;
- eventos de tamaño acotado;
- operaciones previstas para LSP, documentos, build, cancelación y destrucción.

El header es un contrato de revisión, no una ABI exportada. No se declara enlace Zig/Rust hasta que la implementación Rust, los símbolos exportados, `build.zig` y las pruebas ABI estén alineados.

## Orden de integración

1. Implementar supervisor LSP con reader/writer dedicados y correlación JSON-RPC.
2. Implementar ejecución build incremental/cancelable con eventos.
3. Exportar ABI v1 en Rust y generar bindings Zig desde header.
4. Añadir `IdeRuntime` en `editor/ide/` y crearlo/destruirlo desde `editor/main.zig`.
5. Drenar eventos con presupuesto fijo en `drawFrame`; nunca bloquear.
6. Añadir pruebas de ciclo de vida, proceso huérfano, framing, backpressure, ABI y build cancelado.
7. Conectar UI Code/Problems/Build; capturar UI solo tras ejecución real.

## Restricciones

No se cambian Outliner, Inspector ni Timeline en esta fase. No se añaden logs persistentes ni telemetría. La captura visual recibida es referencia de layout, no prueba de ejecución de esta implementación.
