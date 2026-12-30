# Tamila Editor — paquetes nativos

Módulos Rust del editor (motor Zigine) con una **C ABI estable** (`include/tamila.h`) que consume el
editor escrito en Zig. Un único workspace Cargo; el crate raíz `tamila-ffi` produce `libtamila.{a,so}`
y genera el header con `cbindgen` (`build.rs`).

```
crypto/     b3 (BLAKE3) · sign (ed25519 con separación de dominio)
packaging/  format → compressor → unpack → fs         (.tpk, parches delta, VFS)
network/    proto → connection → ws → mqtt / rpc → protocol
store/      manifest → cache → registry → host · mcp   (plugins, MCP, herramientas)
src/        C ABI (tamila-ffi)         include/tamila.h  (generado)
```

## Uso

```sh
cargo test --workspace          # 139 tests, incluye un programa C real enlazado contra libtamila.a
cargo build --release -p tamila-ffi   # target/release/libtamila.a + include/tamila.h
nix develop                     # (flake.nix; no probado en el entorno de desarrollo)
```

## Crates

| Crate | Qué hace |
|---|---|
| `tamila-b3` | Hash BLAKE3 (one-shot, streaming, keyed, derive), igualdad en tiempo constante, hex/serde |
| `tamila-sign` | Firmas ed25519 estrictas con *contexto* (una firma de "manifest" no vale para "pack") |
| `tamila-format` | Formato `.tpk` v1: `[header][chunks…][índice][footer]`. Índice al final ⇒ escritura sin `Seek`. Validación anti-malformados |
| `tamila-compressor` | Chunking fijo/CDC (gear hash), zstd/Auto, dedupe, escritura en streaming (`PackWriter`), packs reproducibles, **parches delta** a nivel de chunk |
| `tamila-unpack` | `Pack`: lectura aleatoria con caché LRU, verificación total, extracción sin path traversal ni symlinks |
| `tamila-fs` | `Vfs` con montajes superpuestos (overlay), backends `OsFs`/`MemFs`/`PackFs`, `Loader` con caché, `TreeIndex` (ext/nombre/glob) |
| `tamila-proto` | Buffers LE+varint con límites, `Contract`, `Envelope` con CRC32, `Registry` de esquemas (digest), negociación de versión |
| `tamila-connection` | TCP con frames, UDP con ventana anti-replay, control plane (handshake con versión + digest de esquemas, keepalive) |
| `tamila-ws` | WebSocket (ws://) con subprotocolos, origen, límite de mensaje, `SocketPool` con broadcast no bloqueante |
| `tamila-mqtt` | MQTT 3.1.1 QoS 0/1: codec, router con retained/will, broker y cliente sobre WebSocket |
| `tamila-rpc` | JSON-RPC 2.0 bidireccional sobre memoria, TCP, WS y stdio/proceso hijo |
| `tamila-protocol` | Mensajes del editor por grupos (`project`, `asset`, `plugin`, `diagnostics`, `generic`), `Dispatcher`, digest dorado |
| `tamila-manifest` | `manifest.toml` validado, `Capabilities`, `SignedRelease` (firma sobre manifiesto **y** hash del paquete) |
| `tamila-cache` | Object store por contenido: escritura atómica, verificación al leer (cuarentena), GC |
| `tamila-registry` | Índice firmado (re-verificado al cargar, continuidad de firmante), resolvedor semver con backtracking, instalación atómica |
| `tamila-host` | Runtime WASM (wasmtime): fuel, límites de memoria, ABI mínima, capacidades por manifiesto, sin WASI |
| `tamila-mcp` | MCP (tools/resources) servidor y cliente; conectar desde un manifiesto exige `spawn`/`net_hosts` |

## VCS en la misma librería

Con la feature `vcs` (por defecto) `libtamila` también exporta `tamila_vcs_*` (ver `include/tamila.h`), respaldada por
`../../tools/version_control`. El header es el mismo con o sin la feature (cbindgen no evalúa `cfg`): una librería
compilada con `--no-default-features` no tiene esos símbolos.

## Decisiones y notas

- **Renombres respecto a la plantilla**: `mqqt→mqtt`, `flakes.nix→flake.nix`, `protocol/main.rs→lib.rs`,
  `TCP.rs/UDP.rs→tcp.rs/udp.rs`, `B3→b3`, `proto/test→tests`; los `Cargo.toml` por grupo se unificaron en el raíz.
- **ABI de plugins WASM** (v1): exporta `memory`, `tamila_alloc`, `tamila_call`; importa `tamila.log` y
  `tamila.host_call`. Detalle en `store/crates/host/src/lib.rs`.
- **Seguridad**: toda entrada externa (índices, paquetes, mensajes de red, `.tpk`) se valida con límites antes de
  reservar memoria; las firmas cubren el hash del paquete; no hay WASI ni acceso directo a disco/red desde plugins.
- **Límites conocidos**: sin TLS (`ws://` solamente; terminar TLS en un proxy), MQTT sin QoS 2 ni sesiones
  persistentes, MCP solo contenido de texto, resolución de dependencias sin pre-releases especiales.
- **Pendiente de tu lado (no probado aquí)**: Zig y Nix no estaban disponibles en el entorno de desarrollo.

## Integración con Zig (fragmento orientativo, sin probar)

```zig
// build.zig — ajustar a tu versión de Zig
const native = b.addSystemCommand(&.{ "cargo", "build", "--release", "-p", "tamila-ffi" });
exe.step.dependOn(&native.step);
exe.addIncludePath(b.path("native/include"));
exe.addObjectFile(b.path("native/target/release/libtamila.a"));
exe.linkLibC();

// uso
const c = @cImport(@cInclude("tamila.h"));
var pack: ?*c.TamilaPack = null;
if (c.tamila_pack_open("project.tpk", &pack) != c.TAMILA_OK) return error.OpenFailed;
defer c.tamila_pack_free(pack);
```
