{
  description = "typst-shakmaty-engine — a Typst WASM plugin backed by the shakmaty chess crate, replacing a pure-Typst move generator's O(plies) engine walk with native code";

  inputs = {
    rust-projects.url = "github:obazin/rust-projects";
    nixpkgs.follows = "rust-projects/nixpkgs";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { rust-projects, fenix, ... }:
    rust-projects.forEachSystem (
      lib:
      let
        system = lib.pkgs.system;

        # The host toolchain (cargo/rustc/clippy/rustfmt/rust-analyzer) is the
        # canonical pin from rust-projects. It only ships the std library for
        # the HOST target, so cross-compiling to wasm32-unknown-unknown needs
        # an extra rust-std component for that target, fetched for the SAME
        # channel + manifest hash (`toolchainSha256` is the hash of the
        # channel manifest itself -- platform- AND target-independent, so it
        # covers wasm32-unknown-unknown too, not just the host).
        toolchainToml = fromTOML (builtins.readFile lib.toolchainFile);
        channel = toolchainToml.toolchain.channel;

        wasmStd = fenix.packages.${system}.targets.wasm32-unknown-unknown.toolchainOf {
          inherit channel;
          sha256 = lib.toolchainSha256;
        };

        # Host toolchain (cargo, rustc, clippy, rustfmt, rust-analyzer, rust-src)
        # plus the wasm32-unknown-unknown std -- lets `cargo build --target
        # wasm32-unknown-unknown` work in the same shell used for normal
        # native development (tests, clippy, etc. still run on the host).
        toolchain = fenix.packages.${system}.combine [
          lib.toolchain
          wasmStd.rust-std
        ];
      in
      {
        devShells.default = lib.mkRustShell {
          name = "typst-shakmaty-engine";
          inherit toolchain;
          hook = ''
            echo "wasm32-unknown-unknown target ready — cargo build --release --target wasm32-unknown-unknown"
          '';
        };
      }
    );
}
