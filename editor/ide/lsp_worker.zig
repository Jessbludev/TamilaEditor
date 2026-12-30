//! Contrato del worker; nunca iniciar procesos desde el frame loop.
pub const State = enum { stopped, starting, running, stop_requested, exited, failed };
pub const Event = union(enum) {
    state_changed: State,
    diagnostics_ready: u64,
    protocol_error: []const u8,
    process_exited: ?i32,
};
