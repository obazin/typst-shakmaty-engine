// Minimal usage: build the CBOR input `(fen: <optional starting FEN>, moves:
// <array of SAN strings>)`, call `p.positions(..)`, decode the CBOR result.
// Output is an array of `(fen, san, capture, check, checkmate, kind)` --
// index 0 is the starting position (no san/capture/etc.), one entry per ply
// after that.
#let p = plugin("../target/wasm32-unknown-unknown/release/typst_shakmaty_engine.wasm")

#let input = cbor.encode((
  moves: ("e4", "e5", "Nf3", "Nc6", "Bb5", "a6"),
))
#let positions = cbor(p.positions(input))

#for pos in positions [
  - #if "san" in pos [#pos.san (#pos.kind)#if pos.check [+]#if pos.checkmate [#"#"]] else [start]: #raw(pos.fen)
]
