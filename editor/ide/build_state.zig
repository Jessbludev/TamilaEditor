//! Estado de presentación; ejecución real pertenece a tools/build-orchestrator.
pub const BuildId = u64;
pub const State = enum { idle, planning, queued, running, succeeded, failed, cancel_requested, cancelled };
pub const Event = union(enum) {
    state_changed: State,
    step_started: []const u8,
    step_finished: []const u8,
    output_available: []const u8,
    artifact_ready: []const u8,
    failed: []const u8,
};
