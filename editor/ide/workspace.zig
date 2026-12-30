//! Contrato de estado del workspace; implementación runtime pendiente.
pub const WorkspaceId = u64;
pub const DocumentId = u64;
pub const State = enum { closed, opening, ready, degraded };
pub const DocumentRef = struct { id: DocumentId, uri: []const u8, language_id: []const u8 };
