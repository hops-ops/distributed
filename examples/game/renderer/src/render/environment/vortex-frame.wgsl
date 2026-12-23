// Shared by the volume integration and its world-space projection.
struct VortexFrame {
    foot:vec4<f32>, // rebased ground XYZ, analytic time
    form:vec4<f32>, // wind, radius, moisture, dust
    bend:vec4<f32>, // lean XZ, sway, phase
    bounds:vec4<f32>, // cloud base, outer radius, fade, tip
    eye:vec4<f32>,
    plane:vec4<f32>,
    right:vec4<f32>,
    up:vec4<f32>,
    sun:vec4<f32>,
    air:vec4<f32>,
    flash:vec4<f32>,
    light:vec4<f32>, // daylight, night, sunset, rain
};
const VORTEX_SIZE=vec2(192u,224u);
