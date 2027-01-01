// build.zig — build del core Zig + shell de editor ImGui + capa de plataforma.
//
//   zig build                 -> binario en zig-out/bin/tamila-editor
//   zig build run             -> ejecuta el editor
//   zig build -Doptimize=ReleaseFast
//   zig build test            -> tests del core y de la capa de plataforma
//   zig build platform-scan   -> puerta de calidad sobre el repositorio
//   zig build platform-release-> binarios de publicación por target
//
// Target: solo 64 bits (x86_64 / aarch64). La IU es ImGui + GLFW en C++, enlazado
// por C ABI (editor/imgui_bridge.h); el core y los paneles son Zig.
const std = @import("std");

// O(módulos del grafo de build): se ejecuta una vez por invocación de `zig build`.
pub fn build(b: *std.Build) void {
    const target = b.standardTargetOptions(.{});
    const optimize = b.standardOptimizeOption(.{});

    // ── ImGui + GLFW (C++) ────────────────────────────────────────────────
    const imgui = b.addLibrary(.{
        .name = "imgui",
        .root_module = b.createModule(.{
            .target = target,
            .optimize = optimize,
            .link_libc = true,
            .link_libcpp = true,
        }),
    });
    imgui.root_module.addIncludePath(b.path("vendor/imgui"));
    imgui.root_module.addCSourceFiles(.{
        .files = &.{
            "vendor/imgui/imgui.cpp",
            "vendor/imgui/imgui_draw.cpp",
            "vendor/imgui/imgui_tables.cpp",
            "vendor/imgui/imgui_widgets.cpp",
            "vendor/imgui/backends/imgui_impl_glfw.cpp",
            "vendor/imgui/backends/imgui_impl_opengl3.cpp",
            "editor/imgui_bridge.cpp",
            "editor/viewport_gl.cpp",
        },
        .flags = &.{ "-std=c++17", "-DIMGUI_ENABLE_DOCKING" },
    });
    imgui.root_module.addIncludePath(b.path("vendor/stb"));
    imgui.root_module.addIncludePath(b.path("tools/tool-api/include"));
    imgui.root_module.linkSystemLibrary("glfw", .{});
    imgui.root_module.linkSystemLibrary("GL", .{});

    // ── Editor (Zig) ──────────────────────────────────────────────────────
    const exe = b.addExecutable(.{
        .name = "tamila-editor",
        .root_module = b.createModule(.{
            .root_source_file = b.path("editor/main.zig"),
            .target = target,
            .optimize = optimize,
            .link_libc = true,
        }),
    });
    exe.root_module.addIncludePath(b.path("editor"));
    exe.root_module.linkLibrary(imgui);

    // El bus de eventos vive en core/ y lo consume el editor: un módulo Zig
    // explícito, porque un fichero no puede importar fuera de su directorio.
    exe.root_module.addImport("event", b.addModule("event", .{
        .root_source_file = b.path("core/event/bus.zig"),
        .target = target,
        .optimize = optimize,
    }));

    // Zig 0.17 ya no tiene @cImport: el puente C se traduce con "zig translate-c"
    // y se expone al código Zig como el módulo importable "c".
    // ABI del Micro IDE: staticlib de Rust (tools/ide-bridge).
    const cargo = b.option([]const u8, "cargo", "Ejecutable de cargo") orelse "cargo";
    const ide_lib = b.addSystemCommand(&.{ cargo, "build", "--release", "-p", "tamila-ide", "--manifest-path", "tools/Cargo.toml", "--target-dir", "tools/target" });
    ide_lib.setCwd(b.path("."));
    exe.step.dependOn(&ide_lib.step);
    exe.root_module.addObjectFile(b.path("tools/target/release/libtamila_ide.a"));
    exe.root_module.linkSystemLibrary("gcc_s", .{});

    const translate_c = b.addTranslateC(.{
        .root_source_file = b.path("editor/imgui_bridge.h"),
        .target = target,
        .optimize = optimize,
    });
    translate_c.addIncludePath(b.path("tools/tool-api/include"));
    exe.root_module.addAnonymousImport("c", .{
        .root_source_file = translate_c.getOutput(),
    });

    const shading = b.addModule("shading", .{
        .root_source_file = b.path("core/shading/graph.zig"),
        .target = target,
        .optimize = optimize,
    });
    exe.root_module.addImport("shading", shading);
    const hmf_dir = "engine/zigine/work/src/asset/hmf/";
    exe.root_module.addImport("hmf", b.createModule(.{ .root_source_file = b.path(hmf_dir ++ "hmf.zig"), .target = target, .optimize = optimize }));
    const ktx = b.createModule(.{ .root_source_file = b.path(hmf_dir ++ "ktx2.zig"), .target = target, .optimize = optimize, .link_libc = true, .link_libcpp = true });
    ktx.addIncludePath(b.path(hmf_dir ++ "vendor/basisu/transcoder"));
    for ([_][]const u8{ "ktx2_shim.cpp", "vendor/basisu/transcoder/basisu_transcoder.cpp", "vendor/basisu/zstd/zstddeclib.c" }) |src| {
        ktx.addCSourceFile(.{ .file = b.path(b.fmt("{s}{s}", .{ hmf_dir, src })), .flags = &.{ "-fno-strict-aliasing", "-fno-sanitize=undefined", "-DNDEBUG", "-w" } });
    }
    exe.root_module.addImport("hmf_ktx2", ktx);

    const test_step = b.step("test", "Tests del core y de la capa de plataforma");
    test_step.dependOn(&b.addRunArtifact(b.addTest(.{ .root_module = shading })).step);

    // ── Audio (core/audio) ───────────────────────────────────────────────
    const kati_mod = b.addModule("kati", .{ .root_source_file = b.path("third_party/kati/zig/src/kati.zig"), .target = target, .optimize = optimize });
    const audio = b.addModule("audio", .{ .root_source_file = b.path("core/audio/audio.zig"), .target = target, .optimize = optimize });
    audio.addImport("kati", kati_mod);
    test_step.dependOn(&b.addRunArtifact(b.addTest(.{ .root_module = audio })).step);

    // ── Bake Lua -> .pbr (solo authoring: el runtime no enlaza Lua) ─────
    const lua_c = b.addTranslateC(.{ .root_source_file = b.path("tools/audio_bake/lua_c.h"), .target = target, .optimize = optimize });
    lua_c.addIncludePath(b.path("vendor/lua"));
    const bake = b.createModule(.{ .root_source_file = b.path("tools/audio_bake/bake.zig"), .target = target, .optimize = optimize, .link_libc = true });
    bake.addImport("audio", audio);
    bake.addImport("lua", lua_c.createModule());
    bake.addIncludePath(b.path("vendor/lua"));
    var lua_files: [26][]const u8 = undefined;
    for ([_][]const u8{ "lapi", "lcode", "lctype", "ldebug", "ldo", "ldump", "lfunc", "lgc", "llex", "lmem", "lobject", "lopcodes", "lparser", "lstate", "lstring", "ltable", "ltm", "lundump", "lvm", "lzio", "lauxlib", "lbaselib", "lcorolib", "lmathlib", "lstrlib", "ltablib" }, &lua_files) |name, *file| {
        file.* = b.fmt("vendor/lua/{s}.c", .{name});
    }
    // Semilla de hashing fija: el mismo script produce el mismo banco.
    bake.addCSourceFiles(.{ .files = &lua_files, .flags = &.{ "-std=c99", "-Dluai_makeseed(L)=0u" } });
    test_step.dependOn(&b.addRunArtifact(b.addTest(.{ .root_module = bake })).step);

    const bake_exe = b.addExecutable(.{ .name = "tamila-bake", .root_module = b.createModule(.{ .root_source_file = b.path("tools/audio_bake/main.zig"), .target = target, .optimize = optimize }) });
    bake_exe.root_module.addImport("bake", bake);
    b.installArtifact(bake_exe);
    b.step("audio-bake", "Compila tamila-bake sin el editor").dependOn(&b.addInstallArtifact(bake_exe, .{}).step);

    // ── Salida al dispositivo (miniaudio) ───────────────────────────────
    const play_mod = b.createModule(.{ .root_source_file = b.path("tools/audio_play/play.zig"), .target = target, .optimize = optimize, .link_libc = true });
    play_mod.addImport("audio", audio);
    play_mod.addIncludePath(b.path("vendor/miniaudio"));
    play_mod.addCSourceFile(.{ .file = b.path("tools/audio_play/device.c"), .flags = &.{ "-std=c11", "-fno-sanitize=undefined" } });
    test_step.dependOn(&b.addRunArtifact(b.addTest(.{ .root_module = play_mod })).step);
    const play_exe = b.addExecutable(.{ .name = "tamila-play", .root_module = play_mod });
    b.installArtifact(play_exe);
    b.step("audio-play", "Compila tamila-play sin el editor").dependOn(&b.addInstallArtifact(play_exe, .{}).step);

    // ── Fixtures y bench de audio ────────────────────────────────────────
    for ([_][2][]const u8{ .{ "audio-fixtures", "core/fixtures_main.zig" }, .{ "audio-bench", "core/bench_main.zig" } }) |entry| {
        const tool = b.addExecutable(.{ .name = entry[0], .root_module = b.createModule(.{ .root_source_file = b.path(entry[1]), .target = target, .optimize = if (std.mem.eql(u8, entry[0], "audio-bench")) .ReleaseFast else optimize }) });
        tool.root_module.addImport("audio", audio);
        const run_tool = b.addRunArtifact(tool);
        run_tool.setCwd(b.path("."));
        b.step(entry[0], entry[1]).dependOn(&run_tool.step);
    }

    b.installArtifact(exe);

    const run = b.addRunArtifact(exe);
    run.step.dependOn(b.getInstallStep());
    run.addPassthruArgs(); // "zig build run -- <args>"
    const run_step = b.step("run", "Ejecuta el editor");
    run_step.dependOn(&run.step);

    // ── Capa de plataforma (platform/) ───────────────────────────────────
    // Capa de host: describe los targets por los que se publica y produce
    // los binarios. El core del protocolo (third_party/kati/zig) no se toca:
    // sigue siendo freestanding.
    const profiles_mod = b.addModule("profiles", .{
        .root_source_file = b.path("platform/sdk/src/profiles.zig"),
        .target = target,
        .optimize = optimize,
    });
    const toolchain_mod = b.addModule("toolchain", .{
        .root_source_file = b.path("platform/sdk/src/toolchain.zig"),
        .target = target,
        .optimize = optimize,
    });
    toolchain_mod.addImport("profiles", profiles_mod);
    const sdk_mod = b.addModule("kati_build_sdk", .{
        .root_source_file = b.path("platform/sdk/src/api.zig"),
        .target = target,
        .optimize = optimize,
    });
    sdk_mod.addImport("profiles", profiles_mod);
    sdk_mod.addImport("toolchain", toolchain_mod);

    // Contrato compartido por las dos herramientas de la capa.
    const jsonout_mod = b.addModule("jsonout", .{
        .root_source_file = b.path("platform/lib/jsonout.zig"),
        .target = target,
        .optimize = optimize,
    });
    const scanreport_mod = b.addModule("scanreport", .{
        .root_source_file = b.path("platform/lib/scanreport.zig"),
        .target = target,
        .optimize = optimize,
    });
    const manifest_mod = b.addModule("manifest", .{
        .root_source_file = b.path("platform/lib/manifest.zig"),
        .target = target,
        .optimize = optimize,
    });
    const archive_mod = b.addModule("archive", .{
        .root_source_file = b.path("platform/lib/archive.zig"),
        .target = target,
        .optimize = optimize,
    });
    const textscan_mod = b.addModule("textscan", .{
        .root_source_file = b.path("platform/lib/textscan.zig"),
        .target = target,
        .optimize = optimize,
    });

    // Puerta de calidad: vive en tools/ porque es una utilidad del editor
    // (escáneres), pero comparte contrato con la capa de plataforma.
    const kati_scan = b.addExecutable(.{
        .name = "kati-scan",
        .root_module = b.createModule(.{
            .root_source_file = b.path("tools/kati-scan/src/scan.zig"),
            .target = target,
            .optimize = optimize,
        }),
    });
    kati_scan.root_module.addImport("textscan", textscan_mod);
    kati_scan.root_module.addImport("jsonout", jsonout_mod);
    b.installArtifact(kati_scan);

    // Generador de publicación: produce los binarios por target.
    const kati_release = b.addExecutable(.{
        .name = "kati-release",
        .root_module = b.createModule(.{
            .root_source_file = b.path("platform/release/src/release.zig"),
            .target = target,
            .optimize = optimize,
        }),
    });
    kati_release.root_module.addImport("profiles", profiles_mod);
    kati_release.root_module.addImport("toolchain", toolchain_mod);
    kati_release.root_module.addImport("manifest", manifest_mod);
    kati_release.root_module.addImport("archive", archive_mod);
    kati_release.root_module.addImport("scanreport", scanreport_mod);
    kati_release.root_module.addImport("jsonout", jsonout_mod);
    b.installArtifact(kati_release);

    // ── Tests de la capa de plataforma ────────────────────────────────────
    const platform_test_step = b.step("platform-test", "Tests de la capa de plataforma");
    const platform_test_files = [_]struct { file: []const u8, imports: []const []const u8 }{
        .{ .file = "platform/sdk/src/interface.zig", .imports = &.{} },
        .{ .file = "platform/sdk/src/profiles.zig", .imports = &.{} },
        .{ .file = "platform/sdk/src/toolchain.zig", .imports = &.{"profiles"} },
        .{ .file = "platform/sdk/src/api.zig", .imports = &.{"profiles"} },
        .{ .file = "platform/sdk/src/abi.zig", .imports = &.{ "profiles", "toolchain" } },
        .{ .file = "platform/sdk/src/sdk_bridge.zig", .imports = &.{} },
        .{ .file = "platform/lib/jsonout.zig", .imports = &.{} },
        .{ .file = "platform/lib/scanreport.zig", .imports = &.{} },
        .{ .file = "platform/lib/manifest.zig", .imports = &.{} },
        .{ .file = "platform/lib/archive.zig", .imports = &.{} },
        .{ .file = "platform/lib/textscan.zig", .imports = &.{} },
        .{ .file = "platform/release/src/release.zig", .imports = &.{ "profiles", "toolchain", "manifest", "archive", "scanreport", "jsonout" } },
        .{ .file = "tools/kati-scan/src/scan.zig", .imports = &.{ "textscan", "jsonout" } },
    };
    for (platform_test_files) |entry| {
        const m = b.createModule(.{
            .root_source_file = b.path(entry.file),
            .target = target,
            .optimize = optimize,
        });
        for (entry.imports) |name| {
            if (std.mem.eql(u8, name, "profiles")) {
                m.addImport("profiles", profiles_mod);
            } else if (std.mem.eql(u8, name, "toolchain")) {
                m.addImport("toolchain", toolchain_mod);
            } else if (std.mem.eql(u8, name, "manifest")) {
                m.addImport("manifest", manifest_mod);
            } else if (std.mem.eql(u8, name, "archive")) {
                m.addImport("archive", archive_mod);
            } else if (std.mem.eql(u8, name, "scanreport")) {
                m.addImport("scanreport", scanreport_mod);
            } else if (std.mem.eql(u8, name, "textscan")) {
                m.addImport("textscan", textscan_mod);
            } else if (std.mem.eql(u8, name, "jsonout")) {
                m.addImport("jsonout", jsonout_mod);
            }
        }
        const t = b.addTest(.{ .root_module = m });
        const run_test = b.addRunArtifact(t);
        // Los tests leen y escriben rutas relativas a la raíz del repositorio.
        run_test.setCwd(b.path("."));
        platform_test_step.dependOn(&run_test.step);
        test_step.dependOn(&run_test.step);
    }

    // ── Puerta de calidad y publicación ───────────────────────────────────
    const scan_run = b.addRunArtifact(kati_scan);
    scan_run.addArgs(&.{ "--root", "." });
    scan_run.addArgs(&.{ "--policy", "platform/policy/scan-policy.json" });
    scan_run.addArgs(&.{ "--report", "platform/binary/scan-report.json" });
    const platform_scan_step = b.step("platform-scan", "Puerta de calidad sobre el repositorio");
    platform_scan_step.dependOn(&scan_run.step);

    const release_run = b.addRunArtifact(kati_release);
    release_run.addArgs(&.{ "--targets", "platform/targets" });
    release_run.addArgs(&.{ "--out", "platform/binary/out" });
    release_run.addArgs(&.{ "--scan-report", "platform/binary/scan-report.json" });
    // Un target sin toolchain se registra como not_built con su motivo: es un
    // informe, no una publicación fallida. El modo estricto (la herramienta
    // sale con MissingTargets) sigue disponible al ejecutarla directamente.
    release_run.addArgs(&.{"--allow-missing"});
    const platform_release_step = b.step("platform-release", "Binarios de publicación por target");
    platform_release_step.dependOn(&release_run.step);
}
