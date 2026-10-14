# typst-shakmaty-engine

A Typst [WASM plugin](https://typst.app/docs/reference/foundations/plugin/) that resolves a chess game's SAN move list to positions using [shakmaty](https://github.com/niklasf/shakmaty) — a native, well-optimized Rust chess library — instead of a pure-Typst move generator.

## Why

Any Typst chess package that draws board diagrams needs, at some point, to answer "what does the board look like after move N of this game?". Doing that correctly requires a full legal-move generator: SAN is only unambiguous once you know which of a position's legal moves it refers to, and check/checkmate detection needs the same machinery. Implemented in pure Typst script (as e.g. [`staunton`](https://typst.app/universe/package/staunton)'s `engine.typ` does), this is legal, but slow: interpreted, not compiled, and re-run for every ply of every game that needs a diagram. For a 52-game, fully-diagrammed tournament bulletin this cost was measured at roughly **30 seconds**, almost entirely inside that one subsystem — see the benchmark below.

`shakmaty` solves the exact same problem (SAN resolution, legal move generation, check/mate detection) natively, at native speed. This plugin exposes it to Typst through the narrowest possible interface: **starting FEN + SAN list in, resulting FEN + move metadata out, one call per game.** Nothing about board rendering, notation formatting, comments, NAGs, or diagram placement lives here or needs to change to use it — a caller re-parses each returned FEN through whatever FEN-to-position path it already has, so this plugin's output never needs to match any particular host package's internal data structures.

## Measured result

The same 52-game PGN (4,446 real moves, full legality/disambiguation/check/mate) that took ~30s through a pure-Typst engine resolves through this plugin in **~0.2s** — about 150-160× faster, and consistent with `shakmaty`'s own well-known sub-millisecond-per-game performance (the remainder is Typst's CBOR marshaling and plugin-call overhead, not `shakmaty` itself).

## Interface

One exported function, `positions`, taking and returning [CBOR](https://cbor.io/)-encoded bytes (Typst's `cbor.encode`/`cbor(..)`).

**Input** — a map:

```
{
  fen: "<starting FEN>",       // optional; defaults to the standard start
  moves: ["e4", "e5", "Nf3", ...]  // SAN tokens, in play order
}
```

**Output** — an array, one entry per ply, index 0 being the starting position:

```
[
  { fen: "...", capture: false, check: false, checkmate: false },
  { fen: "...", san: "e4", capture: false, check: false, checkmate: false, kind: "double-push",
    from: "e2", to: "e4", piece: "pawn", color: "white" },
  ...
]
```

`kind` is one of `"normal"`, `"double-push"`, `"en-passant"`, `"castle-k"`, `"castle-q"`, `"promotion"` — the vocabulary a hand-rolled Typst move dict would already use, so a thin host-side wrapper can carry it straight through.

Each moved ply also carries the fully resolved move in that same host vocabulary — `from`/`to` square names, `piece` (the moving kind, `"pawn"`..`"king"`), `color` (`"white"`/`"black"`), and, when applicable, `capture-kind` (the captured piece's kind) and `promotion` (the promoted-to kind). For castling, `to` is the **king's** destination (the g/c file on its back rank) — the shape a hand-rolled move dict records — not shakmaty's internal rook square. This lets a host answer "what were this move's squares/pieces?" (move badges, last-move highlights) by a field read instead of re-running an interpreted legal-move generator per diagram.

An illegal or ambiguous SAN token is a hard error (`Result::Err`, surfaced by Typst as a compile error naming the offending ply and token) — matching the semantics of any correct SAN resolver, not a partial/best-effort result.

PGN's null-move token (`"--"`, or `"Z0"`) — the editorial convention some annotated game collections use to attach a comment to a ply without an actual move being played — is accepted: it swaps the side to move and clears en-passant rights, with no board change, and no move fields (`kind`/`from`/`to`/`piece`/`color`/`capture-kind`/`promotion`) on its `Ply`. Like a real null move, it's a hard error while the side to move is in check (there being no board change to avert the check with).

See `examples/basic.typ` for a complete, minimal usage example.

## Building

This project's Rust toolchain comes from a [Nix flake](https://github.com/obazin/rust-projects) shared across every Rust project in this estate, extended here with the `wasm32-unknown-unknown` target (added via `fenix.combine`, pinned to the exact same channel + manifest hash as the host toolchain — see `flake.nix`).

```sh
nix develop        # or: direnv allow, with .envrc's `use flake`
cargo build --release --target wasm32-unknown-unknown
```

The plugin is `target/wasm32-unknown-unknown/release/typst_shakmaty_engine.wasm`.

Without a dev shell, `nix build` produces the same plugin at `result/lib/typst_shakmaty_engine.wasm`, and `nix flake check` builds it and runs `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` under the pinned toolchain.

## Scope / what this is not

This is the engine building block only — verified standalone against real game data, not yet wired into any host package. Integrating it into `staunton` (replacing `engine.typ`'s `is-square-attacked`/`legal-moves`/`san-to-move`/`_mainline-positions` with calls into this plugin, behind the same public API) is a separate, larger undertaking against that package's own source, not done here.

## License

`shakmaty` is GPL-3.0-or-later; this crate is licensed the same way.
