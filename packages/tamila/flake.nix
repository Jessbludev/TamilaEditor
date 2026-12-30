{
  description = "Tamila Editor — paquetes nativos (Rust) con C ABI para el editor en Zig";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let pkgs = nixpkgs.legacyPackages.${system}; in {

        # libtamila (estática + dinámica) y include/tamila.h
        packages.default = pkgs.rustPlatform.buildRustPackage {
          pname = "tamila-native";
          version = "0.1.0";
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;
          nativeBuildInputs = [ pkgs.cbindgen ];
          doCheck = true;
          postInstall = ''
            mkdir -p $out/lib $out/include
            find target -maxdepth 3 -path '*release*' \( -name 'libtamila.a' -o -name 'libtamila.so' -o -name 'libtamila.dylib' \) -exec cp {} $out/lib/ \;
            cp include/tamila.h $out/include/
          '';
        };

        devShells.default = pkgs.mkShell {
          packages = with pkgs; [ rustc cargo rustfmt clippy cbindgen zig gcc pkg-config ];
          RUST_BACKTRACE = "1";
        };
      });
}
