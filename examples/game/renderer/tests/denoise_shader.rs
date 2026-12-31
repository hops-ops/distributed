//! Keep both scene-depth variants and the denoiser's material bindings valid.
use distributed_game_three::material::MATERIAL_GUIDE_WGSL;
use naga::valid::{Capabilities, ValidationFlags, Validator};

#[test]
fn material_guided_rays_validate_with_single_and_multisampled_depth() {
    let source = format!(
        "{MATERIAL_GUIDE_WGSL}\n{}",
        include_str!("../src/render/denoise.wgsl")
    );
    let single = source.replace("texture_depth_multisampled_2d", "texture_depth_2d");
    for source in [source, single] {
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
    }
}
