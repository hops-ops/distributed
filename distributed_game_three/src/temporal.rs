//! Temporal sampling and history for the WebGPU backend.
pub use distributed_game_render::temporal::*;

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod packing;

/// A 32-sample Halton cycle in input pixels. Advance on presentation only.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn jitter(frame: u32) -> [f64; 2] {
    [2, 3].map(|base| {
        let mut index = 1 + frame % 32;
        let mut fraction = 1.;
        let mut offset = -0.5;
        while index != 0 {
            fraction /= f64::from(base);
            offset += fraction * f64::from(index % base);
            index /= base;
        }
        offset
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn jitter_covers_subpixels_once_per_cycle() {
        let offsets = std::array::from_fn::<_, 32, _>(|i| super::jitter(i as u32));
        assert_eq!(offsets[0], [0., 1. / 3. - 0.5]);
        for (i, &xy) in offsets.iter().enumerate() {
            assert_eq!(super::jitter(32 + i as u32), xy);
            assert!(!offsets[..i].contains(&xy));
            assert!(xy.into_iter().all(|x| x.abs() < 0.5));
        }
    }

    #[test]
    fn native_and_upscale_resolves_are_valid() {
        use naga::valid::{Capabilities, ValidationFlags, Validator};
        for upscale in [false, true] {
            let body = include_str!("gpu/temporal/resolve.wgsl");
            let source = format!("const UPSCALE = {upscale};\n{body}");
            let module = naga::front::wgsl::parse_str(&source)
                .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
            Validator::new(ValidationFlags::all(), Capabilities::empty())
                .validate(&module)
                .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
        }
    }

    #[test]
    fn camera_and_deformation_share_the_motion_and_coverage_outputs() {
        use naga::valid::{Capabilities, ValidationFlags, Validator};
        let source = concat!(
            include_str!("gpu/temporal.wgsl"),
            include_str!("gpu/temporal/objects.wgsl"),
            "fn deform(p:vec3f, n:vec3f, uv:vec2f)->vec3f { return p + u.custom[0].xyz; }"
        );
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|err| panic!("{}", err.emit_to_string(source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|err| panic!("{}", err.emit_to_string(source)));
    }
}
