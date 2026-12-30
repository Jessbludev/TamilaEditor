//! Prueba manual del cliente LSP contra el Goose real: `cargo run --example lsp_probe archivo.goose`
use tamila_goose::{GooseCompiler, GooseLsp};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::fs::canonicalize(std::env::args().nth(1).ok_or("falta archivo")?)?;
    let text = std::fs::read_to_string(&path)?;
    let uri = format!("file://{}", path.display());
    let mut lsp = GooseLsp::start(&GooseCompiler::discover()?)?;
    lsp.initialize(&format!("file://{}", path.parent().ok_or("sin carpeta")?.display()))?;
    lsp.did_open(&uri, "goose", 1, &text)?;
    loop {
        let msg = lsp.read_message()?;
        if msg["method"] == "textDocument/publishDiagnostics" {
            println!("{}", msg["params"]);
            break;
        }
    }
    lsp.shutdown()?;
    Ok(())
}
