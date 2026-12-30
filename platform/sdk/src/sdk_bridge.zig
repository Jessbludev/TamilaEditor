//! Bridge between the kati Build SDK and the editor.
//!
//! The editor (Rust) and the core (C++) talk to the SDK through the C ABI
//! (abi.zig). This module is the typed side of that bridge: it turns the
//! catalog of targets into the two things the editor actually asks for.
//!
//!   1. a publish plan: which targets this host can produce right now;
//!   2. a compliance view: which certification checklist applies to a target
//!      and what it demands of the game (saves, suspension, controllers).
//!
//! The bridge never builds anything and never hides a missing toolchain: a
//! target that cannot be produced is reported with the reason.
//!
//! BIG O por frame: no aplica. Cold path: una vez por sesion del editor.
//! Complejidad: O(n) targets.

const std = @import("std");
const api = @import("api.zig");
const interface = @import("interface.zig");

pub const Target = interface.Target;
pub const ToolchainProbe = interface.ToolchainProbe;

/// What the editor may offer the user for one target.
pub const PublishState = enum {
    /// The target can be produced in this environment.
    available,
    /// The toolchain is not installed here.
    missing_toolchain,
    /// A licensed SDK is required and is not installed.
    missing_sdk,
    /// The target needs a different host OS.
    wrong_host,
    /// The target is not part of the catalog.
    unknown,

    pub fn label(self: PublishState) []const u8 {
        return @tagName(self);
    }

    pub fn actionable(self: PublishState) bool {
        return self == .available;
    }
};

pub const PublishEntry = struct {
    target: Target,
    state: PublishState,
    /// Human readable explanation when the target is not actionable.
    reason: []const u8 = "",
};

pub const Plan = struct {
    entries: []const PublishEntry,

    pub fn available(self: Plan) usize {
        var n: usize = 0;
        for (self.entries) |e| {
            if (e.state.actionable()) n += 1;
        }
        return n;
    }

    pub fn blocked(self: Plan) usize {
        return self.entries.len - self.available();
    }
};

/// Build the publish plan for a catalog.
pub fn plan(arena: std.mem.Allocator, catalog: api.Catalog, probes: []const ToolchainProbe) !Plan {
    const entries = try arena.alloc(PublishEntry, catalog.count());
    for (catalog.targets, 0..) |t, i| {
        entries[i] = .{ .target = t, .state = .unknown };
        if (i >= probes.len) continue;
        const probe = probes[i];
        if (probe.available) {
            entries[i].state = .available;
        } else if (probe.missing_sdk) {
            entries[i].state = .missing_sdk;
        } else {
            entries[i].state = .missing_toolchain;
        }
        entries[i].reason = probe.reason;
    }
    return .{ .entries = entries };
}

/// The certification checklist of a target, as the editor shows it.
pub const Compliance = struct {
    target_id: []const u8,
    certification: []const u8,
    items: []const []const u8,
};

/// The checklist of each console target. These are design requirements, not
/// paperwork: they say how the game saves, suspends and recovers.
pub const console_checklists = [_]Compliance{
    .{
        .target_id = "ps5",
        .certification = "TRC",
        .items = &.{
            "integridad de guardados",
            "recuperacion ante desconexion de control",
            "ciclo de vida de la aplicacion",
        },
    },
    .{
        .target_id = "switch",
        .certification = "Lotcheck",
        .items = &.{
            "modo suspension",
            "comportamiento de Joy-Con",
            "resistencia a corrupcion de datos",
        },
    },
    .{
        .target_id = "xbox-series",
        .certification = "Xbox",
        .items = &.{
            "integridad de guardados",
            "quick resume",
            "reglas de suspension equivalentes a TRC",
        },
    },
};

pub fn complianceFor(target_id: []const u8) ?Compliance {
    for (console_checklists) |c| {
        if (std.mem.eql(u8, c.target_id, target_id)) return c;
    }
    return null;
}

test "plan counts the blocked targets" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const targets = [_]Target{.{
        .id = "linux-x64",
        .title = "Linux",
        .triple = "x86_64-linux-gnu",
        .os = "linux",
        .arch = "x86_64",
        .family = "desktop",
        .console = false,
        .toolchain = .zig,
        .support = .{},
        .certification = null,
    }};
    const catalog = api.Catalog{ .arena = arena.allocator(), .targets = &targets };
    const probes = [_]ToolchainProbe{.{ .available = true }};
    const p = try plan(arena.allocator(), catalog, &probes);
    try std.testing.expectEqual(@as(usize, 1), p.available());
    try std.testing.expectEqual(@as(usize, 0), p.blocked());
}

test "console checklists are keyed by target id" {
    const c = complianceFor("switch").?;
    try std.testing.expectEqualStrings("Lotcheck", c.certification);
    try std.testing.expectEqual(@as(usize, 3), c.items.len);
    try std.testing.expect(complianceFor("linux-x64") == null);
}
