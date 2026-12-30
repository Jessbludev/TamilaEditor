# Verificación de la entrega A-B-C (Linux)
- verify.sh en verde con Goose v2026.8 en PATH.
- `worker.rs` no estaba declarado como módulo (nunca se compilaba): añadido a lib.rs.
- `examples/lsp_probe.rs`: initialize, didOpen y publishDiagnostics funcionan contra `goose lsp`.
- Goose usa llaves: `fn main() { }`.
- Pendiente: supervisor LSP multihilo, ABI C exportada, host Zig (pestañas Code y Problems).
