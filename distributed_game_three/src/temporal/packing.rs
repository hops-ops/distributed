//! Lossless storage for immutable motion geometry. The scene still owns the
//! original mesh, vertex order and animation weights.

use std::collections::HashMap;

/// The high bit of the target stride marks an offset table at the start of
/// the storage buffer. A WebGPU storage binding has far fewer than 2³¹ words.
const SHARED: u32 = 1 << 31;

#[derive(Default)]
pub(crate) struct MorphTable {
    pub words: Vec<u32>,
    pub stride: u32,
}

/// Input is vertex-major, one XYZ triplet of f32 bits per morph target.
/// Repeated seams and rigid accessories often have identical displacement
/// for every target. Share those columns only if the offset table pays for
/// itself. Both paths store consecutive XYZs with no vec4 padding.
pub(crate) fn pack(values: &[[u32; 3]], targets: usize) -> MorphTable {
    if values.is_empty() {
        return MorphTable::default();
    }
    let vertices = values.len() / targets;
    let mut columns = HashMap::with_capacity(vertices);
    let mut words = Vec::with_capacity(vertices);
    for row in values.chunks_exact(targets) {
        let next = columns.len();
        let column = *columns.entry(row).or_insert(next);
        words.push((vertices + 3 * column) as u32);
    }
    let shared_words = vertices + 3 * targets * columns.len();
    let shared = shared_words < values.len() * 3;
    let stride = 3 * if shared { columns.len() } else { vertices };
    if !shared {
        words.clear();
    }
    let offset = words.len();
    words.resize(offset + targets * stride, 0);
    let mut write = |row: &[[u32; 3]], column: usize| {
        for (target, delta) in row.iter().enumerate() {
            let start = offset + target * stride + 3 * column;
            words[start..start + 3].copy_from_slice(delta);
        }
    };
    if shared {
        for (row, column) in columns {
            write(row, column);
        }
    } else {
        for (column, row) in values.chunks_exact(targets).enumerate() {
            write(row, column);
        }
    }
    MorphTable {
        words,
        stride: stride as u32 | if shared { SHARED } else { 0 },
    }
}

/// A single 16-bit index still occupies four bytes in a GPU buffer.
pub(crate) fn narrow_indices(indices: &[u32]) -> Option<Vec<u16>> {
    if indices.len() < 2 || indices.iter().any(|&i| i > u32::from(u16::MAX)) {
        return None;
    }
    Some(indices.iter().map(|&i| i as u16).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morph_addresses_recover_each_target_without_rounding_or_reordering() {
        let a = [0., -0., 1.].map(f32::to_bits);
        let b = [f32::MIN_POSITIVE, -0.125, 2.].map(f32::to_bits);
        let c = [0., 0., 1.].map(f32::to_bits);
        for (source, targets, shared) in [
            (vec![], 0, false),
            (vec![a, b, c, b], 2, false),
            (vec![a, b, c, b, a, b, c, b], 2, true),
            (vec![a, b, a], 1, false), // An offset table would break even.
            (vec![c, c, c, c], 1, true),
        ] {
            let table = pack(&source, targets);
            assert_eq!(table.stride & SHARED != 0, shared);
            assert!(table.words.len() <= source.len() * 3);
            for (i, expected) in source.iter().enumerate() {
                let vertex = i / targets;
                let first = if shared {
                    table.words[vertex] as usize
                } else {
                    3 * vertex
                };
                let start = first + i % targets * (table.stride & !SHARED) as usize;
                assert_eq!(&table.words[start..start + 3], expected);
            }
        }
    }

    #[test]
    fn index_packing_preserves_the_order_and_never_truncates() {
        let indices = [65535, 0, 13, 0, 42, 65535];
        let packed = narrow_indices(&indices).unwrap();
        assert!(indices.into_iter().eq(packed.into_iter().map(u32::from)));
        assert!(narrow_indices(&[0, 1, 65536]).is_none());
        assert!(narrow_indices(&[1]).is_none());
    }
}
