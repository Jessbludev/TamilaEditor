//! Host del Micro IDE: documento, pestañas Code/Problems y puente con tamila-ide.
//! La UI solo encola y drena; el LSP vive en hilos de Rust.
const std = @import("std");
const c = @import("c");

const capacity = 256 * 1024;
const max_problems = 200;
const debounce_frames = 18;

const Problem = struct { line: u32, column: u32, severity: u8, message: [200:0]u8 };

pub const Ide = struct {
    handle: ?*c.tamila_ide_handle = null,
    buffer: [capacity:0]u8 = @splat(0),
    path_input: [512:0]u8 = @splat(0),
    path: [4096:0]u8 = @splat(0),
    open_doc: bool = false,
    dirty: bool = false,
    pending_change: u32 = 0,
    version: i64 = 0,
    checked_version: i64 = 0,
    problems: [max_problems]Problem = undefined,
    problem_count: usize = 0,
    state: [:0]const u8 = "LSP detenido",
    status: [:0]const u8 = "Sin documento",
    payload: [64 * 1024]u8 = undefined,
    build_state: [:0]const u8 = "Sin compilar",
    building: bool = false,
    log: [16 * 1024:0]u8 = @splat(0),
    log_len: usize = 0,

    pub fn deinit(self: *Ide) void {
        if (self.handle) |h| c.tamila_ide_destroy(h);
        self.handle = null;
    }

    fn start(self: *Ide) void {
        if (self.handle != null) return;
        const dir = std.fs.path.dirname(std.mem.sliceTo(&self.path, 0)) orelse ".";
        var root: [4096]u8 = undefined;
        const rootz = std.fmt.bufPrintSentinel(&root, "{s}", .{dir}, 0) catch return;
        var config = std.mem.zeroes(c.tamila_ide_config_v1);
        config.struct_size = @sizeOf(c.tamila_ide_config_v1);
        config.abi_version = c.TAMILA_IDE_ABI_VERSION;
        config.workspace_root_utf8 = rootz.ptr;
        if (c.tamila_ide_create(&config, &self.handle) != c.TAMILA_IDE_OK) {
            self.handle = null;
            self.state = "Goose no encontrado (PATH o TAMILA_GOOSE_COMPILER)";
            return;
        }
        if (c.tamila_ide_lsp_start(self.handle) != c.TAMILA_IDE_OK) {
            self.deinit();
            self.state = "No se pudo arrancar goose lsp";
        }
    }

    /// E/S explícita por acción del usuario. Un archivo inexistente se crea vacío.
    pub fn open(self: *Ide, io: std.Io, path: []const u8) void {
        if (self.dirty) {
            self.status = "Guarda antes de abrir otro archivo";
            return;
        }
        var input: [4096]u8 = undefined;
        const zpath = std.fmt.bufPrintSentinel(&input, "{s}", .{path}, 0) catch return;
        const cwd = std.Io.Dir.cwd();
        const data = cwd.readFileAlloc(io, path, std.heap.c_allocator, .limited(capacity)) catch |err| switch (err) {
            error.FileNotFound => blk: {
                cwd.writeFile(io, .{ .sub_path = path, .data = "" }) catch {
                    self.status = "No se pudo crear el archivo";
                    return;
                };
                break :blk std.heap.c_allocator.alloc(u8, 0) catch return;
            },
            else => {
                self.status = "No se pudo leer (máximo 256 KiB)";
                return;
            },
        };
        defer std.heap.c_allocator.free(data);
        if (!std.unicode.utf8ValidateSlice(data) or std.mem.indexOfScalar(u8, data, 0) != null) {
            self.status = "El archivo no es texto UTF-8";
            return;
        }
        var real: [4096]u8 = undefined;
        if (std.c.realpath(zpath.ptr, &real) == null) return;
        if (self.open_doc and self.handle != null) _ = c.tamila_ide_document_close(self.handle, &self.path);
        const abs = std.mem.sliceTo(&real, 0);
        @memset(&self.path, 0);
        @memcpy(self.path[0..abs.len], abs);
        @memset(&self.buffer, 0);
        @memcpy(self.buffer[0..data.len], data);
        const shown = path[0..@min(path.len, self.path_input.len - 1)];
        @memmove(self.path_input[0..shown.len], shown);
        self.path_input[shown.len] = 0;
        self.open_doc = true;
        self.dirty = false;
        self.pending_change = 0;
        self.problem_count = 0;
        self.version += 1;
        self.status = "Abierto";
        self.start();
        if (self.handle) |h| _ = c.tamila_ide_document_open(h, &self.path, &self.buffer, data.len, self.version);
    }

    pub fn save(self: *Ide, io: std.Io) void {
        if (!self.open_doc) return;
        const path = std.mem.sliceTo(&self.path, 0);
        var tmp: [4200]u8 = undefined;
        const tmp_path = std.fmt.bufPrint(&tmp, "{s}.tamila-tmp", .{path}) catch return;
        const cwd = std.Io.Dir.cwd();
        self.status = "Error al guardar";
        cwd.writeFile(io, .{ .sub_path = tmp_path, .data = std.mem.sliceTo(&self.buffer, 0) }) catch return;
        cwd.rename(tmp_path, cwd, path, io) catch return;
        self.dirty = false;
        self.status = "Guardado";
    }

    /// Una vez por frame, haya o no pestaña visible.
    pub fn poll(self: *Ide) void {
        const h = self.handle orelse return;
        if (self.pending_change > 0) {
            self.pending_change -= 1;
            if (self.pending_change == 0) {
                const text = std.mem.sliceTo(&self.buffer, 0);
                if (c.tamila_ide_document_change(h, &self.path, &self.buffer, text.len, self.version) != c.TAMILA_IDE_OK)
                    self.pending_change = 1;
            }
        }
        for (0..16) |_| {
            var event = std.mem.zeroes(c.tamila_ide_event_v1);
            var needed: usize = 0;
            if (c.tamila_ide_poll_event(h, &event, &self.payload, self.payload.len, &needed) != c.TAMILA_IDE_OK) break;
            if (event.kind == c.TAMILA_IDE_EVENT_LSP_STATE and event.payload_length == 0) {
                self.state = switch (event.code) {
                    2 => "LSP iniciando",
                    3 => "LSP listo",
                    6 => "LSP falló",
                    else => "LSP detenido",
                };
            } else if (event.kind == c.TAMILA_IDE_EVENT_BUILD_STATE) {
                self.building = event.code == 1;
                self.build_state = switch (event.code) {
                    1 => "Compilando...",
                    2 => "Compilación correcta",
                    4 => "Cancelada",
                    else => "Compilación fallida",
                };
                self.append(self.payload[0..needed]);
            } else if (event.kind == c.TAMILA_IDE_EVENT_BUILD_OUTPUT) {
                self.append(self.payload[0..needed]);
            } else if (event.kind == c.TAMILA_IDE_EVENT_DIAGNOSTICS) {
                self.parse(self.payload[0..needed]);
                self.checked_version = self.version;
            }
        }
    }

    fn append(self: *Ide, text: []const u8) void {
        if (text.len == 0) return;
        var n = @min(text.len, self.log.len - self.log_len - 1);
        while (n > 0 and !std.unicode.utf8ValidateSlice(text[0..n])) n -= 1;
        @memcpy(self.log[self.log_len..][0..n], text[0..n]);
        self.log_len += n;
        self.log[self.log_len] = '\n';
        self.log_len += 1;
        self.log[self.log_len] = 0;
    }

    pub fn build(self: *Ide, io: std.Io) void {
        if (!self.open_doc or self.building) return;
        if (self.dirty) self.save(io);
        if (self.dirty) return;
        const h = self.handle orelse return;
        self.log_len = 0;
        self.log[0] = 0;
        if (c.tamila_ide_build_start(h, &self.path) == c.TAMILA_IDE_OK) self.building = true;
    }

    pub fn drawBuild(self: *Ide, ui: ?*c.TamilaUi, io: std.Io) void {
        const visible = c.tamila_ui_begin(ui, "Build", 0);
        defer c.tamila_ui_end(ui);
        if (!visible) return;
        if (c.tamila_ui_button(ui, "Guardar y compilar")) self.build(io);
        c.tamila_ui_same_line(ui);
        if (c.tamila_ui_button(ui, "Cancelar")) {
            if (self.handle) |h| _ = c.tamila_ide_build_cancel(h);
        }
        c.tamila_ui_same_line(ui);
        c.tamila_ui_text(ui, self.build_state.ptr);
        c.tamila_ui_separator(ui);
        c.tamila_ui_text(ui, &self.log);
    }

    fn parse(self: *Ide, payload: []const u8) void {
        self.problem_count = 0;
        var lines = std.mem.tokenizeScalar(u8, payload, '\n');
        while (lines.next()) |line| {
            if (self.problem_count == max_problems) break;
            var f = std.mem.splitScalar(u8, line, '\t');
            const row = std.fmt.parseInt(u32, f.next() orelse continue, 10) catch continue;
            const col = std.fmt.parseInt(u32, f.next() orelse continue, 10) catch continue;
            const sev = std.fmt.parseInt(u8, f.next() orelse continue, 10) catch continue;
            const msg = f.rest();
            const p = &self.problems[self.problem_count];
            p.* = .{ .line = row, .column = col, .severity = sev, .message = @splat(0) };
            var n = @min(msg.len, p.message.len);
            while (n > 0 and !std.unicode.utf8ValidateSlice(msg[0..n])) n -= 1;
            @memcpy(p.message[0..n], msg[0..n]);
            self.problem_count += 1;
        }
    }

    pub fn drawCode(self: *Ide, ui: ?*c.TamilaUi, io: std.Io) void {
        const visible = c.tamila_ui_begin(ui, "Code", 0);
        defer c.tamila_ui_end(ui);
        if (!visible) return;
        _ = c.tamila_ui_input_text(ui, "Archivo", &self.path_input, self.path_input.len);
        c.tamila_ui_same_line(ui);
        if (c.tamila_ui_button(ui, "Abrir")) self.open(io, std.mem.sliceTo(&self.path_input, 0));
        c.tamila_ui_same_line(ui);
        if (c.tamila_ui_button(ui, "Guardar")) self.save(io);
        var line: [256]u8 = undefined;
        const info = std.fmt.bufPrintSentinel(&line, "{s}{s}  |  {s}  |  {d} problemas", .{ self.status, if (self.dirty) " (sin guardar)" else "", self.state, self.problem_count }, 0) catch return;
        c.tamila_ui_text(ui, info.ptr);
        if (!self.open_doc) return;
        var marks: [max_problems]c_int = undefined;
        for (self.problems[0..self.problem_count], 0..) |p, i| marks[i] = @intCast(p.line);
        if (c.tamila_ui_code(&self.buffer, self.buffer.len + 1, &marks, @intCast(self.problem_count))) {
            self.dirty = true;
            self.version += 1;
            self.pending_change = debounce_frames;
        }
    }

    pub fn drawProblems(self: *Ide, ui: ?*c.TamilaUi) void {
        const visible = c.tamila_ui_begin(ui, "Problems", 0);
        defer c.tamila_ui_end(ui);
        if (!visible) return;
        if (self.problem_count == 0) {
            c.tamila_ui_text(ui, if (self.checked_version > 0) "Sin problemas" else "Abre un archivo .goose");
            return;
        }
        for (self.problems[0..self.problem_count]) |*p| {
            var line: [320]u8 = undefined;
            const text = std.fmt.bufPrintSentinel(&line, "{s} {d}:{d}  {s}", .{ if (p.severity == 1) "error" else "aviso", p.line + 1, p.column + 1, std.mem.sliceTo(&p.message, 0) }, 0) catch continue;
            c.tamila_ui_text(ui, text.ptr);
        }
    }
};
