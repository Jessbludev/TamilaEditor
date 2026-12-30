# Build component of the kati Build SDK.
#
# One derivation per target: it builds the static library of the protocol
# core. The core is freestanding, so the component has no libc dependency for
# the freestanding targets.
#
#   nix-build platform/build/build_component.nix --argstr target x86_64-linux-gnu

{ pkgs ? import <nixpkgs> { }
, target ? "x86_64-linux-gnu"
, zig ? pkgs.zig
}:

pkgs.stdenv.mkDerivation {
  pname = "kati-core";
  version = "0.7.0";
  src = ../..;
  nativeBuildInputs = [ zig ];
  dontBuild = true;
  buildPhase = ''
    runHook preBuild
    cd zig
    zig build lib --prefix $out -Doptimize=fast -Dtarget=${target}
    runHook postBuild
  '';
  installPhase = ''
    runHook preInstall
    mkdir -p $out/lib $out/include
    cp ../c/include/kati.h $out/include/
    runHook postInstall
  '';
  meta = {
    description = "kati protocol core (static library) for ${target}";
    license = lib.licenses.asl20;
  };
}
