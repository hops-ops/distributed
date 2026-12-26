//! Pieces as bytes, for the network and for storage. A piece that is whole is
//! only named.
use super::{Loose, Piece, Plan, MOST};

/// Set in a seat's number where the voxels follow.
const WORN: u16 = 1 << 15;

fn bytes(plan: &Plan, seat: u16) -> Option<usize> {
    Some(plan.seats.get(usize::from(seat))?.volume().div_ceil(8))
}

/// Pieces, one after the other.
pub fn pack(plan: &Plan, pieces: &[Piece]) -> Vec<u8> {
    let mut out = Vec::new();
    for piece in pieces {
        let whole = *piece == plan.whole(piece.seat);
        let name = piece.seat | if whole { 0 } else { WORN };
        out.extend(name.to_le_bytes());
        if !whole {
            let cells = piece.cells.0.iter().flat_map(|w| w.to_le_bytes());
            out.extend(cells.take(bytes(plan, piece.seat).unwrap_or(0)));
        }
    }
    out
}

/// The pieces in [`pack`]ed bytes, or nothing if these are of another plan.
pub fn unpack(plan: &Plan, mut data: &[u8]) -> Option<Vec<Piece>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let name = u16::from_le_bytes(data.get(..2)?.try_into().ok()?);
        data = &data[2..];
        let seat = name & !WORN;
        let long = bytes(plan, seat)?;
        let mut piece = plan.whole(seat);
        if name & WORN != 0 {
            let mut cells = [0; MOST / 8];
            cells[..long].copy_from_slice(data.get(..long)?);
            data = &data[long..];
            let words = cells.as_chunks::<8>().0;
            for (whole, left) in piece.cells.0.iter_mut().zip(words) {
                *whole &= u64::from_le_bytes(*left);
            }
        }
        out.push(piece);
    }
    Some(out)
}

/// Add loose pieces: seven numbers for where they are and how they are turned,
/// how many bytes follow, and the pieces.
pub fn pack_loose(plan: &Plan, loose: &Loose, out: &mut Vec<u8>) {
    let pieces = pack(plan, &loose.pieces);
    for v in loose.at.iter().chain(&loose.turn) {
        out.extend(v.to_le_bytes());
    }
    out.extend((pieces.len() as u32).to_le_bytes());
    out.extend(pieces);
}

/// All that [`pack_loose`] put there. What makes no sense is left out.
pub fn unpack_loose(plan: &Plan, mut data: &[u8]) -> Vec<Loose> {
    let mut out = Vec::new();
    while let Some((head, rest)) = data.split_at_checked(32) {
        let mut words = head.as_chunks::<4>().0.iter().copied();
        let mut number = || f32::from_le_bytes(words.next().expect("eight words"));
        let at = std::array::from_fn(|_| number());
        let turn = std::array::from_fn(|_| number());
        let long = u32::from_le_bytes(words.next().expect("eight words")) as usize;
        let Some((pieces, rest)) = rest.split_at_checked(long) else {
            break;
        };
        data = rest;
        if let Some(pieces) = unpack(plan, pieces).filter(|p| !p.is_empty()) {
            out.push(Loose { at, turn, pieces });
        }
    }
    out
}

/// What of the plan stands no longer as it was built: each such seat, then the
/// pieces still in it.
pub fn pack_damage(plan: &Plan, standing: &[Piece]) -> Vec<u8> {
    let mut left = vec![Vec::new(); plan.seats.len()];
    for piece in standing {
        left[usize::from(piece.seat)].push(*piece);
    }
    let mut out = Vec::new();
    for (seat, pieces) in left.iter().enumerate() {
        let seat = seat as u16;
        if pieces[..] != [plan.whole(seat)] {
            out.extend(seat.to_le_bytes());
            out.push(pieces.len() as u8);
            out.extend(pack(plan, pieces));
        }
    }
    out
}

/// The pieces that stand, from [`pack_damage`]. Nothing is damaged where the
/// bytes make no sense.
pub fn unpack_damage(plan: &Plan, data: &[u8]) -> Vec<Piece> {
    let mut left: Vec<Vec<Piece>> = (0..plan.seats.len() as u16)
        .map(|seat| vec![plan.whole(seat)])
        .collect();
    let mut data = data;
    while let [a, b, count, rest @ ..] = data {
        let seat = u16::from_le_bytes([*a, *b]);
        let Some(long) = bytes(plan, seat) else { break };
        // Parts of a stone are never whole, so they are all of one length.
        let worn = rest.get(1).is_some_and(|high| high & 0x80 != 0);
        let long = usize::from(*count) * if worn { 2 + long } else { 2 };
        let Some(pieces) = rest.get(..long).and_then(|d| unpack(plan, d)) else {
            break;
        };
        left[usize::from(seat)] = pieces;
        data = &rest[long..];
    }
    left.into_iter().flatten().collect()
}
