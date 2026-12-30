# tamila-goose

Adaptador del compilador oficial [aardappel/goose](https://github.com/aardappel/goose) para TamilaEditor Lab.

## CLI
- Descubrimiento por `TAMILA_GOOSE_COMPILER` o `PATH`.
- `version`, `check` (opcional `--offline`) y emisión C + depfile.
- Argumentos pasados directamente a `Command`; no se usa shell.

## LSP
`GooseLsp` inicia `goose lsp`, implementa framing `Content-Length`/JSON-RPC 2.0, `initialize`, `initialized`, `didOpen`, `didChange`, `didClose`, lectura de mensajes y `shutdown`. La lectura es síncrona: debe vivir en un worker del editor. El host todavía debe enrutar `textDocument/publishDiagnostics` al modelo de diagnósticos y exponer el estado mediante el C ABI; esta crate no debe invocarse desde el hilo de render.

## Ejemplo
```rust
use tamila_goose::{GooseCompiler, GooseLsp};
let compiler = GooseCompiler::discover()?;
let mut lsp = GooseLsp::start(&compiler)?;
let capabilities = lsp.initialize("file:///workspace/project")?;
lsp.did_open("file:///workspace/project/main.goose", "goose", 1, "// source")?;
// Consumir read_message() desde worker y enrutar publishDiagnostics.
let _ = capabilities;
```
