//! Shared local light grid, plus its WebGPU assignment and shading programs.
//! [`Frame`] is the same device-independent reference used for shader validation.

pub use distributed_game_render::cluster::*;

#[cfg(target_arch = "wasm32")]
pub mod gpu;

/// WGSL data layout shared by the capture tools, binning kernel and materials.
fn layout() -> String {
    format!(
        "const DG_CAPACITY = {MAX_LIGHTS}u;\nconst DG_BINS = vec3<u32>({}u,{}u,{}u);\nconst DG_STEP = {:?};\n{}",
        GRID[0], GRID[1], GRID[2], DEPTH_STEP, include_str!("cluster/layout.wgsl")
    )
}

/// Fragment library for an additional read-only storage buffer in group 1.
/// `dg_cluster(world_position)` selects a surface list and `dg_air(uv)` the
/// list along a ray (bottom-left 0,0 to top-right 1,1).
#[must_use]
pub fn shader(binding: u32) -> String {
    format!(
        "{}\n@group(1) @binding({binding}) var<storage,read> dg_lights: DgLightGrid;\n{}",
        layout(),
        include_str!("cluster/query.wgsl")
    )
}

/// Surface and light library including the standard point, spot and
/// rectangular distributions. Call `dg_local_lighting(surface, position,
/// eye_direction, layers)` and add the result to the surface emission.
#[must_use]
pub fn surface_shader(binding: u32) -> String {
    surface_with(
        binding,
        "fn dg_incident(l: DgLocalLight, p: vec3<f32>, toward: vec3<f32>, d2: f32) -> vec3<f32> {
        return l.power * dg_attenuation(l, toward, d2);
    }",
    )
}

/// Like [`surface_shader`], with a custom WGSL function for the incoming RGB
/// intensity. The signature is `dg_incident(light: DgLocalLight, p: vec3<f32>,
/// toward: vec3<f32>, distance_squared: f32) -> vec3<f32>`. The caller
/// supplies the cutoff inside the radius, e.g. using `dg_attenuation`.
/// Return zero outside the light's range and on the back side of a
/// [one-sided rectangle](Shape::Rectangle). The grid can omit both.
#[must_use]
pub fn surface_with(binding: u32, profile: &str) -> String {
    [
        shader(binding).as_str(),
        crate::material::SURFACE_WGSL,
        profile,
        include_str!("cluster/lighting.wgsl"),
    ]
    .join("\n")
}

/// The complete assignment program, available for offline shader validation.
#[must_use]
pub fn assignment_shader() -> String {
    format!("{}\n{}", layout(), include_str!("cluster/assign.wgsl"))
}

#[cfg(test)]
mod tests;
