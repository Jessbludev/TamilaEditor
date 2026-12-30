# tools/

Cada tool es un crate que implementa `tamila_tool_api::Tool` y se registra en un `ToolHost`.
`formatter`, `shader_editor` y `macros` están vacíos a la espera de decisión de desarrollo.
Ver `../README.md` para las reglas de dependencia.


## Goose y builds
- `goose-language`: adaptador CLI y cliente JSON-RPC/LSP para Goose.
- `build-orchestrator`: grafo determinista de tareas para Desktop/Web/Android, con ejecución sin shell y validación de artefactos.
