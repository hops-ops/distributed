//! Round-to-nearest-even f16 stores, matching `@pmndrs/denoiser-ffx`.
//!
//! Chrome on Metal truncates f16 storage writes toward zero. The WGSL files
//! already wrap every f16 `textureStore` with `rn16_4`, so this module only
//! documents the host-side twin used by tests.

/// Nearest f16 value to `x`, ties to even, returned as f32.
#[must_use]
#[cfg_attr(not(test), allow(dead_code))]
pub fn round_half(x: f32) -> f32 {
    let b = x.to_bits();
    let s = b & 0x8000_0000;
    let a = b & 0x7fff_ffff;
    if a >= 0x7f80_0000 {
        return x;
    }
    if a >= 0x3880_0000 {
        let r = (a + 0xfff + ((a >> 13) & 1)) & 0xffff_e000;
        let bits = if r >= 0x4780_0000 {
            s | 0x7f80_0000
        } else {
            s | r
        };
        return f32::from_bits(bits);
    }
    let e = a >> 23;
    if e < 102 {
        return f32::from_bits(s);
    }
    let m = (a & 0x7f_ffff) | 0x80_0000;
    let sh = 126 - e;
    let hw = 1u32 << (sh - 1);
    let lo = m & ((hw << 1) - 1);
    let mut q = m >> sh;
    if lo > hw || (lo == hw && (q & 1) == 1) {
        q += 1;
    }
    f32::from_bits(s | ((q as f32) * 2f32.powi(-24)).to_bits())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_half_keeps_one_and_zero() {
        assert_eq!(round_half(0.0), 0.0);
        assert_eq!(round_half(1.0), 1.0);
        assert_eq!(round_half(-2.0), -2.0);
    }

    #[test]
    fn shaders_round_f16_stores() {
        let tile = include_str!("shaders/shadows_tile.wgsl");
        assert!(
            tile.contains("fn rn16_4"),
            "shadow tile shader lost f16 rounding"
        );
        let resolve = include_str!("shaders/reflections_resolve.wgsl");
        assert!(
            resolve.contains("fn rn16_4"),
            "reflection resolve shader lost f16 rounding"
        );
    }
}
