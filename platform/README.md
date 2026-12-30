# platform/ — capa de plataforma del Tamila Editor Lab

Esta capa responde a una pregunta: **¿qué se publica, para qué plataformas y con
qué evidencia?** No es el core, ni la UI, ni el estado del juego.

    platform/
      targets/     perfiles JSON por target: la fuente única de verdad
      sdk/         API y ABI de la capa (Zig + cabecera C + sonda en C)
      lib/         contrato compartido por las dos herramientas
      release/     generador de publicación
      policy/      política de la puerta de calidad
      build/       glue de construcción (make, cmake, nix)
      binary/      salida generada (manifiesto, checksums, paquetes)

El protocolo de serialización es `third_party/kati/`: sigue siendo **freestanding**
(sin allocator, sin OS, sin threads) y esta capa no lo modifica. Lo que hace es
describirlo por target y publicar sus binarios.

## Los perfiles son la fuente de verdad

Cada target es un JSON en `platform/targets/<id>.json` con el esquema
`kati-target/1`:

- `triple`, `os`, `arch`, `family`, `console`;
- `toolchain`: qué binario se busca en PATH, qué variable apunta al SDK con
  licencia, qué comando compila y en qué directorio;
- `artifacts`: lo que **exige** el target; si no aparece, no se publica;
- `features`: las capacidades del formato que ese target publica;
- `package`: cómo se empaqueta.

El manifiesto se **genera** a partir de los perfiles; nunca se escribe a mano.

Catorce perfiles: `linux-x64`, `linux-arm64`, `linux-musl`, `macos-arm64`,
`macos-x64`, `windows-x64`, `windows-arm64`, `android-arm64`,
`android-arm64-32`, `ios-arm64`, `web-wasm`, `ps5`, `switch`,
`xbox-series`.

## Fail closed

Un target sin toolchain, sin el SDK con licencia que exige, o sin el sistema
operativo anfitrión se registra como `not_built` **con el motivo**. Nunca como
publicado. El generador no intenta compilar a ciegas ni adivina.

Los targets de consola declaran el contrato y el checklist de certificación, pero
no se construyen en este repositorio: su SDK es propietario y está bajo NDA. El
build va en un repositorio privado con la toolchain licenciada.

## La puerta de calidad

Antes de publicar nada, el árbol pasa por `tools/kati-scan` (dos pasadas:
nativa en Zig y profunda en Python). La **política** es lo único que decide qué
se excluye (`platform/policy/scan-policy.json`) y las dos pasadas la leen con
las mismas reglas, así que ven el mismo árbol.

El manifiesto lleva el digest del informe de la puerta: un binario publicado se
puede rastrear hasta el escaneo que lo aprobó.

## Comandos

    zig build platform-test       tests de la capa
    zig build platform-scan       puerta de calidad sobre el repositorio
    zig build platform-release    binarios de publicación por target

    make -C platform scan
    make -C platform release
    make -C platform abi-check    la ABI C, comprobada desde C
    make -C platform targets      lista los perfiles
    platform/scripts/build.sh     pipeline completo: tools, puerta, publicación

    cmake -S platform -B build   glue para hosts CMake
    nix-build platform/build/release.nix

## La ABI

`platform/sdk/include/kati_build.h` y `platform/sdk/src/abi.zig` son un
contrato: se cambian juntos. Exporta `kati_build_target_count`,
`kati_build_target_at` y `kati_build_probe_target`, con códigos de estado
estables (0..5 congelados), buffers propiedad del llamante y sin estado mutable
global.

El entorno **lo inyecta el llamante**: la biblioteca nunca lee el entorno del
proceso, para que un host embebido sin entorno siga siendo un host válido. La
decisión está en `docs/DECISIONS/ADR-0005-capa-de-plataforma.md`.

La sonda en C (`platform/sdk/tests/abi_probe.c`) compila la cabecera, enlaza
contra la librería y comprueba los códigos de estado: es la forma de detectar
que la cabecera y el Zig han divergido.

## Limitaciones medidas

1. **La CLI de host no es portable.** `third_party/kati/zig/src/main.zig` usa
   `std.process.Args`, que no compila para Windows, y la CLI necesita un
   sistema operativo, que WebAssembly freestanding no tiene. El **core** sí es
   portable: la librería se publica en todos los targets cuyo core compila, y
   los perfiles de Windows y web publican solo la librería.
2. **iOS necesita un host macOS.** El perfil declara `host_os = macos` y el
   generador reporta el desajuste en vez de fallar a mitad.
3. **Android necesita el NDK.** El perfil falla cerrado hasta que
   `ANDROID_NDK_HOME` apunte a un NDK instalado.
4. **Los SDK de consola no se distribuyen.** El perfil documenta el contrato.
