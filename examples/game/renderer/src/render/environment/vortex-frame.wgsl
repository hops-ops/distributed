// Shared by the volume integration and its world-space projection.
struct VortexFrame {
    foot:vec4<f32>, // rebased ground XYZ, swirl blend phase
    form:vec4<f32>, // wind, radius, moisture, dust
    bend:vec4<f32>, // lean XZ, sway, wrapped texture phase
    bounds:vec4<f32>, // cloud base, outer radius, fade, tip
    eye:vec4<f32>,
    plane:vec4<f32>,
    right:vec4<f32>,
    up:vec4<f32>,
    sun:vec4<f32>,
    air:vec4<f32>,
    flash:vec4<f32>,
    light:vec4<f32>, // daylight, night, sunset, rain
    motion:vec4<f32>, // bounded column angles, two blend seeds
    contact:vec4<f32>, // grid spacing, min/max slope height, core water fraction
    ground:array<vec4<f32>,13>, // paired delta-height/water samples, 5×5
};
const VORTEX_SIZE=vec2(192u,224u);
