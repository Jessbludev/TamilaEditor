//! Fachada de alto nivel; no contiene framing ni acceso directo a streams.
pub const State = enum { stopped, starting, initializing, ready, degraded, stopping, failed };
pub const Command = union(enum) {
    open_document: struct { id: u64, uri: []const u8, version: u64, text: []const u8 },
    change_document: struct { id: u64, version: u64, text: []const u8 },
    close_document: struct { id: u64, uri: []const u8 },
    stop,
};
