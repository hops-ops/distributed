// Restore the physical fields after deformation. Keep the original phase
// attached to each survey point even as the spectrum moves its position.
fn project_vertex(surface: VertexOut, position: vec3<f32>) -> VertexOut {
    var result = surface;
    result.color = vec4(position.y, surface.uv, 1.0);
    result.uv = sea_phase(position);
    return result;
}
