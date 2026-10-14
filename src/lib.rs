//! Typst WASM plugin: resolves a game's SAN move list to positions.
//!
//! This replaces the O(plies) hot path of a pure-Typst move generator (legal
//! move generation + SAN disambiguation, run once per ply to walk a game from
//! its start) with the same computation done natively via `shakmaty`. The
//! plugin is deliberately narrow: it does exactly what that hot path does --
//! given a starting FEN and an ordered list of SAN tokens, return the
//! resulting position (as a FEN string) after each move, plus the minimal
//! per-move metadata (capture / check / checkmate / move kind) needed to
//! render notation and diagrams -- and nothing else. Everything else (board
//! rendering, notation formatting, comments, NAGs, diagram placement) stays
//! in Typst; a caller re-parses each returned FEN through its own existing
//! FEN-to-position path, so this plugin's output shape never needs to match
//! any particular host package's internal data structures.

use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::san::{San, SanError};
use shakmaty::{CastlingMode, CastlingSide, Chess, Color, EnPassantMode, Position, Role};
use wasm_minimal_protocol::*;

initiate_protocol!();

/// One game's starting position + its ordered SAN move list.
#[derive(Deserialize)]
struct Input {
    /// Starting position, as a FEN string (the standard starting position if
    /// omitted -- covers the common case without every caller needing to
    /// spell it out).
    #[serde(default)]
    fen: Option<String>,
    /// SAN tokens in play order, e.g. `["e4", "e5", "Nf3", ...]`. Trailing
    /// `+`/`#`/NAG-style annotation characters are tolerated (shakmaty's SAN
    /// parser strips them), matching how a PGN's own movetext looks.
    moves: Vec<String>,
}

/// One ply's result: the position after the move (or the starting position,
/// for index 0, where `san`/`capture`/... are all absent).
#[derive(Serialize)]
struct Ply {
    fen: String,
    // `san`/`kind` are genuinely ABSENT for the starting position (index 0);
    // `capture`/`check`/`checkmate` are always present (false rather than
    // missing) so a consumer never needs `.at(.., default: ..)` just to read
    // a flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    san: Option<String>,
    capture: bool,
    check: bool,
    checkmate: bool,
    /// "normal" | "double-push" | "en-passant" | "castle-k" | "castle-q" |
    /// "promotion" -- the same vocabulary a hand-rolled Typst engine would
    /// use for a move dict's `kind` field, so a thin host-side wrapper can
    /// carry it straight through unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    /// Origin / destination square names ("e2" / "e4"). For castling, `to` is
    /// the KING's destination (the g/c file on its back rank), matching the
    /// host's move-dict convention -- NOT shakmaty's `Move::Castle.to()`,
    /// which is the rook's square.
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<String>,
    /// Moving piece kind ("pawn".."king"), mover color ("white"/"black"),
    /// captured piece kind, and promotion piece kind -- the host move-dict
    /// vocabulary, so `_resolved-move` can be a plain field copy instead of a
    /// pure-Typst `legal-moves()` walk per diagram.
    #[serde(skip_serializing_if = "Option::is_none")]
    piece: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "capture-kind")]
    capture_kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    promotion: Option<&'static str>,
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Pawn => "pawn",
        Role::Knight => "knight",
        Role::Bishop => "bishop",
        Role::Rook => "rook",
        Role::Queen => "queen",
        Role::King => "king",
    }
}

fn move_kind(pos: &Chess, mv: &shakmaty::Move) -> &'static str {
    if mv.is_en_passant() {
        return "en-passant";
    }
    if mv.is_castle() {
        return match mv.castling_side() {
            Some(CastlingSide::KingSide) => "castle-k",
            Some(CastlingSide::QueenSide) => "castle-q",
            None => "normal", // unreachable: is_castle() implies a side
        };
    }
    if mv.is_promotion() {
        return "promotion";
    }
    if mv.role() == Role::Pawn {
        if let (Some(from), to) = (mv.from(), mv.to()) {
            let rank_delta = (to.rank() as i8 - from.rank() as i8).abs();
            if rank_delta == 2 {
                return "double-push";
            }
        }
    }
    let _ = pos; // reserved: not currently needed beyond what `mv` itself carries
    "normal"
}

/// Resolve `input.moves` against `input.fen` (or the standard start), one
/// shakmaty position per ply. A CBOR-encoded array of [`Ply`], index 0 being
/// the starting position. An illegal or ambiguous SAN token is a hard error
/// (matching the "unresolvable" semantics of any correct SAN resolver) naming
/// the offending ply and token, not a partial/best-effort result.
///
/// `EnPassantMode::Always` (not `Legal`/`PseudoLegal`): a host's own internal
/// position representation typically records the en-passant target
/// unconditionally after any double pawn push (its `apply`-equivalent has no
/// reason to check capturability -- that's a query concerns of the CONSUMER,
/// not the mover), so a caller re-parsing our FEN needs the same field
/// present to reconstruct an equivalent value. `Legal`/`PseudoLegal` are for
/// FEN meant to be read by other tools/humans (where an uncapturable e.p.
/// square is noise); that's a strict-X-FEN *serialization* concern this
/// plugin's FEN is not subject to, since it's immediately re-parsed, not
/// displayed.
#[wasm_func]
pub fn positions(input: &[u8]) -> Result<Vec<u8>, String> {
    let input: Input =
        ciborium::de::from_reader(input).map_err(|e| format!("invalid input: {e}"))?;

    let start_fen = input
        .fen
        .as_deref()
        .unwrap_or("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
    let fen: Fen = start_fen
        .parse()
        .map_err(|e| format!("invalid starting FEN {start_fen:?}: {e}"))?;
    let mut pos: Chess = fen
        .into_position(CastlingMode::Standard)
        .map_err(|e| format!("invalid starting position {start_fen:?}: {e}"))?;

    let mut out = Vec::with_capacity(input.moves.len() + 1);
    out.push(Ply {
        fen: Fen::from_position(&pos, EnPassantMode::Always).to_string(),
        san: None,
        capture: false,
        check: false,
        checkmate: false,
        kind: None,
        from: None,
        to: None,
        piece: None,
        color: None,
        capture_kind: None,
        promotion: None,
    });

    for (ply, san_str) in input.moves.into_iter().enumerate() {
        let san: San = san_str
            .parse()
            .map_err(|e| format!("ply {}: unparseable SAN {san_str:?}: {e}", ply + 1))?;
        let color = if pos.turn() == Color::White {
            "white"
        } else {
            "black"
        };
        // PGN's null-move convention ("--", or "Z0" in NULL-move-aware
        // exporters) -- editorial books (e.g. annotated game collections)
        // use it to attach a comment to a ply without an actual move being
        // played. No piece moves; only the side to move and en-passant
        // rights change, which is exactly `swap_turn`'s "playing a null
        // move" (shakmaty's own phrase for it). Illegal while in check, same
        // as a real null move in any chess engine (there is no board change
        // to avert the check with).
        if san == San::Null {
            pos = pos.swap_turn().map_err(|_| {
                format!(
                    "ply {}: null move \"{san_str}\" is illegal for {color} (king is in check)",
                    ply + 1
                )
            })?;
            let checkers = pos.checkers();
            let check = checkers.any();
            let checkmate = check && pos.legal_moves().is_empty();
            out.push(Ply {
                fen: Fen::from_position(&pos, EnPassantMode::Always).to_string(),
                san: Some(san_str),
                capture: false,
                check,
                checkmate,
                kind: None,
                from: None,
                to: None,
                piece: None,
                color: None,
                capture_kind: None,
                promotion: None,
            });
            continue;
        }
        let mv = san.to_move(&pos).map_err(|e| {
            // Wording matched to a hand-rolled Typst SAN resolver's own two
            // failure messages (same phrasing a caller/test may already
            // check for), not shakmaty's own `Display` text.
            let msg = match e {
                SanError::IllegalSan => {
                    format!("illegal or unresolvable move \"{san_str}\" for {color}")
                }
                SanError::AmbiguousSan => {
                    format!("ambiguous move \"{san_str}\" for {color}: matches more than one legal move")
                }
            };
            format!("ply {}: {msg}", ply + 1)
        })?;
        let capture = mv.is_capture();
        let kind = move_kind(&pos, &mv);
        let from_sq = mv.from().map(|s| s.to_string());
        let to_sq = Some(match mv.castling_side() {
            // `Move::Castle.to()` is the ROOK's square; the host records the
            // king's g/c-file destination (identical rank to its origin).
            Some(CastlingSide::KingSide) => {
                shakmaty::Square::from_coords(shakmaty::File::G, mv.from().unwrap().rank())
                    .to_string()
            }
            Some(CastlingSide::QueenSide) => {
                shakmaty::Square::from_coords(shakmaty::File::C, mv.from().unwrap().rank())
                    .to_string()
            }
            None => mv.to().to_string(),
        });
        let piece = Some(role_name(mv.role()));
        let mover = Some(if pos.turn() == Color::White {
            "white"
        } else {
            "black"
        });
        let capture_kind = mv.capture().map(role_name);
        let promotion = mv.promotion().map(role_name);
        // `mv` was drawn from `pos.san_candidates`/`castling_moves` above, so
        // it's already proven legal for `pos` -- skip `play`'s redundant
        // re-generation of that same targeted move set just to re-check
        // `is_legal` before it does exactly this.
        pos.play_unchecked(mv);
        // `is_checkmate` recomputes `checkers()` internally; compute it once
        // and derive both flags from it instead of the two calls each doing
        // their own `king_attackers` walk.
        let checkers = pos.checkers();
        let check = checkers.any();
        let checkmate = check && pos.legal_moves().is_empty();
        out.push(Ply {
            fen: Fen::from_position(&pos, EnPassantMode::Always).to_string(),
            san: Some(san_str),
            capture,
            check,
            checkmate,
            kind: Some(kind),
            from: from_sq,
            to: to_sq,
            piece,
            color: mover,
            capture_kind,
            promotion,
        });
    }

    let mut buf = Vec::new();
    ciborium::ser::into_writer(&out, &mut buf).map_err(|e| format!("CBOR encode failed: {e}"))?;
    Ok(buf)
}
