//! Contrato lógico de documento; buffer/widget no conectado.
pub const Status = enum { clean, dirty, saving, save_error };
pub const Snapshot = struct { id: u64, version: u64, uri: []const u8, text_utf8: []const u8, status: Status };
