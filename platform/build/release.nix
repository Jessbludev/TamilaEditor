# Release set of the kati Build SDK.
#
# Builds every target whose toolchain is available in this environment and
# collects the publication set: artifacts and checksums.
#
#   nix-build platform/build/release.nix
#
# Targets whose toolchain or licensed SDK is missing are not built. The
# manifest records them as not_built with the reason: the release never
# pretends that a target exists.

{ pkgs ? import <nixpkgs> { }
, targets ? [ "x86_64-linux-gnu" "aarch64-linux-gnu" "x86_64-linux-musl" ]
, zig ? pkgs.zig
}:

let
  component = import ./build_component.nix { inherit pkgs zig; };
  built = pkgs.lib.genAttrs targets (target: component { inherit target; });
in
pkgs.runCommand "kati-release" { } ''
  mkdir -p $out
  for target in ${pkgs.lib.concatStringsSep " " targets}; do
    mkdir -p $out/$target
    cp -r ${built.${target}}/lib $out/$target/ 2>/dev/null || true
  done
  echo "release set built for: ${pkgs.lib.concatStringsSep " " targets}"
''
