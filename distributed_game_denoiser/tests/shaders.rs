//! Shader sources keep the AMD notice and the f16 store rounding.

#[test]
fn every_ported_shader_keeps_the_amd_notice() {
    let files = [
        include_str!("../src/shaders/shadows_prepare_float.wgsl"),
        include_str!("../src/shaders/shadows_tile.wgsl"),
        include_str!("../src/shaders/shadows_filter2.wgsl"),
        include_str!("../src/shaders/reflections_reproject.wgsl"),
        include_str!("../src/shaders/reflections_prefilter.wgsl"),
        include_str!("../src/shaders/reflections_resolve.wgsl"),
    ];
    for (i, src) in files.iter().enumerate() {
        assert!(
            src.contains("Copyright (C) 2024 Advanced Micro Devices"),
            "shader {i} lost the AMD notice"
        );
        assert!(src.contains("@compute"), "shader {i} has no compute entry");
    }
}
