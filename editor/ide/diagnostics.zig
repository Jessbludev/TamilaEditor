//! Tipos normalizados; conversión UTF-16 requiere tests antes de implementar.
pub const Severity = enum(u8) { error_ = 1, warning = 2, information = 3, hint = 4 };
pub const Position = struct { line: u32, character_utf16: u32 };
pub const Range = struct { start: Position, end: Position };
pub const Diagnostic = struct { range: Range, severity: Severity, code: []const u8, source: []const u8, message: []const u8 };
