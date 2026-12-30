# `editor/ide/` — host del Micro IDE

Esta carpeta contiene el lado Zig del Micro IDE. La ejecución de procesos y los protocolos permanecen en `tools/`.

| Archivo | Responsabilidad |
|---|---|
| `mod.zig` | Fachada y lifecycle del subsistema |
| `workspace.zig` | Raíz, URI, rutas y documentos abiertos |
| `document.zig` | Texto UTF-8, versión, dirty/save y snapshots |
| `diagnostics.zig` | Tipos normalizados y rangos LSP |
| `lsp_client.zig` | Comandos LSP de alto nivel; sin I/O bloqueante |
| `lsp_worker.zig` | Colas, eventos y lifecycle del proceso |
| `build_state.zig` | Solicitudes, estado y artefactos |

## Reglas

- Ninguna función llamada desde `drawFrame` espera procesos, filesystem lento ni respuesta LSP.
- El worker posee proceso y streams; solo él lee stdout y escribe stdin.
- La UI intercambia mensajes de valor mediante colas acotadas.
- Las rutas se validan contra el workspace.
- El código Zig no contiene framing JSON-RPC ni tipos Rust.
- Estos módulos son estructura/contratos en esta fase; se implementarán al fijar la ABI C.
