# TamilaEditor Lab — estado de implementación

## Aplicado en esta revisión

- Nombre visible `TamilaEditor Lab` y selector `Tools` integrados en el shell existente.
- Vistas `Goose Language`, `Procedural` y `Build & Packaging`.
- ADR-0001 y documentación corregidas para `aardappel/goose` como lenguaje; ACP y agentes externos excluidos.
- Nuevo crate `tools/goose-language` (`tamila-goose`) incluido en el workspace Cargo `tools`.
- Adaptador con descubrimiento por `TAMILA_GOOSE_COMPILER`/`PATH`, consulta de versión, `check`, emisión C + depfile y arranque del proceso `goose lsp`.
- Ejecución de procesos con argumentos separados, sin shell.
- Documentación actualizada sobre runtime hash, `--emit-runtime`, `--header`, `export fn` y límites del enlace C.
- `verify.sh` ahora verifica prerequisitos explícitamente y ejecuta tests del workspace `tools`, incluido el adaptador.

## Estado funcional

| Componente | Estado |
|---|---|
| Shell ImGui/Zig y docks | Existente en la base; no recompilado en este entorno |
| Selector Tools | Implementado como UI de selección |
| Adaptador Goose CLI | Código implementado; tests Rust escritos, no ejecutados |
| Goose compiler | Se utiliza el ejecutable oficial; no se incluye ni se redistribuye |
| Goose LSP | Proceso iniciable; falta cliente JSON-RPC y ciclo de vida integrado |
| Procedural Tools | Vistas y contratos previstos; generadores ejecutables pendientes |
| Build Orchestrator | Diseño y CLI adapter parcial; orquestación pendiente |
| Packaging multiplataforma | Pendiente |

## Verificación de este entorno

No están disponibles `cargo`, `rustc`, `zig` ni `glfw3`/OpenGL en `pkg-config`. CMake 3.31.6 y compiladores C/C++ están presentes, pero no hay cabeceras GLFW instaladas. Por ello no se pudo ejecutar `verify.sh`, compilar el shell ni generar capturas nuevas de la UI.

`docs/editor-shell.png` sigue siendo la captura existente de la base anterior; no representa el selector Tools actualizado. No se presenta como captura nueva.

## Próxima etapa

1. Instalar toolchains y dependencias declaradas, con versiones fijadas.
2. Ejecutar `cargo test --workspace` y `zig build`/`zig build test`.
3. Conectar el adaptador Goose al host de la aplicación.
4. Implementar cliente LSP JSON-RPC y Build Orchestrator.
5. Integrar un primer generador procedural determinista y sus pruebas.
6. Ejecutar la aplicación y capturar shell, Tools, Goose, Procedural y Build por separado.


### Avance LSP + Build Orchestrator

- `tamila-goose`: cliente JSON-RPC/LSP con framing `Content-Length`, initialize, notificaciones de documento, lectura de mensajes y shutdown.
- `tamila-build`: grafo determinista, validación de dependencias/ciclos/targets, ejecución argv sin shell y comprobación de artefactos.
- No conectados todavía al hilo/UI Zig: el LSP requiere worker y canal de diagnósticos; el orquestador requiere perfiles de toolchain por plataforma.
- No compilado ni probado con Cargo en este entorno porque Rust/Cargo no están disponibles.
