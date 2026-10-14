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

        # The plugin itself. It imports its I/O functions from the Typst host,
        # so it only links for wasm32-unknown-unknown: a host cdylib build
        # fails with undefined wasm_minimal_protocol_* symbols. The crate has
        # no tests, and its host test harness could not link either.
        plugin = lib.mkRustPackage {
          src = ./.;
          inherit toolchain;
          buildPhase = ''
            runHook preBuild
            cargo build --release --frozen --target wasm32-unknown-unknown
            runHook postBuild
          '';
          doCheck = false;
          # cargo already strips (profile.release.strip); the host strip
          # does not understand wasm.
          dontStrip = true;
          installPhase = ''
            runHook preInstall
            install -Dm444 target/wasm32-unknown-unknown/release/typst_shakmaty_engine.wasm \
              $out/lib/typst_shakmaty_engine.wasm
            runHook postInstall
          '';
        };
      in
      {
        devShells.default = lib.mkRustShell {
          name = "typst-shakmaty-engine";
          inherit toolchain;
          hook = ''
            echo "wasm32-unknown-unknown target ready — cargo build --release --target wasm32-unknown-unknown"
          '';
        };

        packages.default = plugin;

        # build (the wasm plugin), fmt and clippy (on the host), all under the
        # pinned toolchain.
        checks = lib.mkChecks {
          src = ./.;
          inherit toolchain;
          package = plugin;
        };

        formatter = lib.pkgs.nixfmt;
      }
    );
}
