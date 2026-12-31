// Restore the physical fields after deformation. Keep the original phase
// attached to each survey point even as the spectrum moves its position.
fn project_vertex(surface: VertexOut, position: vec3<f32>) -> VertexOut {
    var result = surface;
    result.uv = sea_phase(position);
    // Interpolate the active-pool mask with its triangle. A nearest-post
    // lookup during shading would leave square patches of tidal foam.
    let local = pool_height(result.uv,contact_grid[0].x,climate.ground.w).y;
    // three multiplies the material opacity by color.a, including on
    // untouched ponds. Carry activity and churn on a separate varying.
    result.uv1 = vec2(saturate(local), max(0.,local-1.));
    result.color = vec4(position.y, surface.uv, 1.);
    return result;
}
