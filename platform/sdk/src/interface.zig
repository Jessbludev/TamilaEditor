//! Interface layer of the kati Build SDK.
//!
//! These are the types the rest of the platform layer agrees on. They are
//! deliberately free of allocator and OS dependencies so the same definitions
//! can be projected into the C ABI (abi.zig) and into the editor bridge
//! (sdk_bridge.zig) without translating semantics twice.
//!
//! BIG O por frame: no aplica. Todo este modulo son tipos, no codigo.

const std = @import("std");

/// How a toolchain was resolved for a target.
pub const ToolchainKind = enum {
    zig,
    clang,
    msvc,
    ndk,
    xcode,
    emscripten,
    /// Vendor SDK under NDA (console targets). Never distributed.
    console_sdk,

    pub fn label(self: ToolchainKind) []const u8 {
        return @tagName(self);
    }

    /// Console toolchains require a licensed SDK that cannot be redistributed.
    pub fn isProprietary(self: ToolchainKind) bool {
        return self == .console_sdk;
    }
};

/// Result of probing the environment for a target's toolchain.
pub const ToolchainProbe = struct {
    /// True when the target can be built in this environment.
    available: bool = false,
    /// Resolved path of the toolchain executable, when it was found.
    path: ?[]const u8 = null,
    /// Why the target cannot be built. Empty when it can.
    reason: []const u8 = "",
    /// True when the blocker is a licensed SDK that is not installed.
    missing_sdk: bool = false,
};

/// What the format supports on a given target.
pub const FormatSupport = struct {
    compression: bool = true,
    mux: bool = true,
    schema: bool = true,
    /// The wire format is little endian on every target. The BE flag exists in
    /// the header but is not extended.
    big_endian: bool = false,

    pub fn label(self: FormatSupport) []const u8 {
        if (self.big_endian) return "le+be";
        if (self.compression and self.mux and self.schema) return "completo";
        if (self.schema) return "schema";
        return "minimo";
    }
};

/// A target as seen by the rest of the platform layer.
pub const Target = struct {
    id: []const u8,
    title: []const u8,
    triple: []const u8,
    os: []const u8,
    arch: []const u8,
    family: []const u8,
    console: bool,
    toolchain: ToolchainKind,
    support: FormatSupport,
    /// Certification checklist that applies (TRC, Lotcheck, Xbox). Null when
    /// the target has none.
    certification: ?[]const u8 = null,
};

/// Where a publication target stands.
pub const BuildStatus = enum {
    built,
    /// The toolchain is not installed here. The reason is recorded.
    not_built,
    /// The build ran but did not produce the declared artifacts.
    incomplete,
    /// The build ran and failed.
    failed,

    pub fn label(self: BuildStatus) []const u8 {
        return switch (self) {
            .built => "built",
            .not_built => "not_built",
            .incomplete => "incomplete",
            .failed => "failed",
        };
    }
};

/// Environment lookups are injected so the layer stays testable and does not
/// depend on a global environment.
pub const Environment = struct {
    ctx: *const anyopaque,
    getFn: *const fn (ctx: *const anyopaque, key: []const u8) ?[]const u8,
    pathFn: *const fn (ctx: *const anyopaque) ?[]const u8,

    pub fn get(self: Environment, key: []const u8) ?[]const u8 {
        return self.getFn(self.ctx, key);
    }

    pub fn path(self: Environment) ?[]const u8 {
        return self.pathFn(self.ctx);
    }
};

/// The probe is an interface so a host editor can substitute its own
/// detection (for example, a console SDK installed in a private repo).
pub const Prober = struct {
    ctx: *const anyopaque,
    probeFn: *const fn (ctx: *const anyopaque, target: Target, env: Environment) ToolchainProbe,

    pub fn probe(self: Prober, target: Target, env: Environment) ToolchainProbe {
        return self.probeFn(self.ctx, target, env);
    }
};
