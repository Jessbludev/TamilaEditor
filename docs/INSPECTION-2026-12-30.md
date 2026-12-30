# Inspección técnica y avance — 2026-12-30

## Resultado de inspección

Se inspeccionó el paquete fuente íntegro `TamilaEditorLab-micro-ide-architecture.zip` (ZIP válido) y se comparó con el artefacto `TamilaEditorLab-micro-ide-phaseB-contracts.zip` disponible en el entorno.

**Incidencia del artefacto de Fase B:** el archivo presente termina en mitad de una entrada y no contiene el directorio central ZIP. `zipfile` lo rechaza como `BadZipFile`. No se debe usar ese archivo para actualizar el repositorio. La base recuperable es el ZIP de arquitectura íntegro.

## Hallazgos

1. `GooseLsp::request` leía mensajes hasta encontrar la respuesta correlacionada, pero descartaba notificaciones intermedias del servidor. Esto podía perder `textDocument/publishDiagnostics` durante la inicialización.
2. El cliente `GooseLsp` es síncrono: `read_message` puede bloquear. No es seguro llamarlo desde el frame loop.
3. `GooseLsp::shutdown` esperaba al proceso sin timeout. Un servidor que no responde podía impedir el cierre.
4. `BuildGraph::execute` ejecuta `Command::output()` secuencialmente y bloquea hasta terminar. No ofrece cancelación ni eventos de progreso.
5. El `BuildGraph::plan` actual valida compatibilidad de target sobre todos los pasos del grafo. Para grafos multi-target grandes convendrá planificar desde un nodo/entrypoint y validar solo su clausura de dependencias.

## Correcciones y avance en esta entrega

- El cliente LSP conserva mensajes no correlacionados recibidos mientras espera una respuesta, en vez de descartarlos.
- Se añadió `Drop` defensivo para matar y recoger el proceso Goose si sigue activo al destruir el cliente.
- Se añadió `execute_cancellable` al Build Orchestrator: proceso hijo, drenaje separado de stdout/stderr, comprobación de cancelación y eventos de inicio/salida/fin por paso.
- La cancelación se representa como `BuildError::Cancelled`, nunca como build exitoso.
- Se añadieron pruebas unitarias para eventos de build y cancelación.
- Se documentó el estado real y los límites.

## Límites restantes

- Goose sigue sin supervisor LSP multihilo integrado; el cliente síncrono no debe conectarse directamente a UI.
- La salida del proceso build se publica cuando el proceso termina, no como streaming de chunks en tiempo real. Los eventos son incrementales por paso.
- La cancelación del build usa `Child::kill` para el proceso directo; terminación de grupos de procesos/descendientes por plataforma queda pendiente.
- La ABI C no está exportada ni enlazada en `build.zig`.
- No se ejecutaron tests Rust ni compilación Zig porque el entorno no tiene `cargo`, `rustc` ni `zig`.

## Próximo orden de trabajo

1. Separar el transporte LSP en reader/writer dedicados con correlación de requests y cola de notificaciones.
2. Añadir timeout a initialize/shutdown y cierre con escalado graceful → terminate.
3. Exportar ABI C v1 desde Rust con pruebas de layout/ownership.
4. Generar bindings Zig y crear `IdeRuntime` desde `main.zig`.
5. Añadir pruebas de integración con un servidor LSP de prueba y comandos de build temporizados.
