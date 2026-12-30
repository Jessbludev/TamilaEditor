//! Fachada futura del Micro IDE. Fase A: contratos, sin runtime ni ABI.
pub const workspace = @import("workspace.zig");
pub const document = @import("document.zig");
pub const diagnostics = @import("diagnostics.zig");
pub const lsp_client = @import("lsp_client.zig");
pub const lsp_worker = @import("lsp_worker.zig");
pub const build_state = @import("build_state.zig");
