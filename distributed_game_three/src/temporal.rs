//! Temporal sampling and history for the WebGPU backend.
pub use distributed_game_render::temporal::*;

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod packing;

#[cfg(test)]
mod tests {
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
