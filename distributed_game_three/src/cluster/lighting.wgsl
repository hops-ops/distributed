// An application may replace dg_incident to model, for example, the dipped
// beam of a headlamp. The query, layer check and surface response are shared.
// Incident light must vanish outside light.range and behind rectangles.
fn dg_local_lighting(s: DgSurface, p: vec3<f32>, eye: vec3<f32>, layers: u32) -> vec3<f32> {
    var sum = vec3(0.);
    let clip = dg_lights.view_projection * vec4(p, 1.);
    let depth_bit = dg_depth_bit_clip(clip);
    let list = dg_subset(dg_cluster_clip(clip), countTrailingZeros(depth_bit) - 12u, DG_ENTRY_MASK);
    if list.count == 0u { return sum; }
    let response = dg_prepare_response(s, eye);
    for (var i = 0u; i < list.count; i++) {
        let entry = dg_entry(list, i);
        if (entry & depth_bit) != 0u { continue; }
        let source = dg_source(entry);
        let delta = dg_lights.sources[source].at - p;
        let r2 = dot(delta, delta);
        let range = dg_lights.sources[source].range;
        if r2 >= range * range { continue; }
        if (dg_lights.sources[source].layers & layers) == 0u { continue; }
        // A rectangle cannot illuminate its back side. Reject it before
        // loading its remaining fields or normalizing the incident ray.
        if dg_lights.sources[source].shape == 2u &&
            dot(dg_lights.sources[source].direction, delta) >= 0. { continue; }
        let toward = delta * inverseSqrt(max(r2, .000001));
        let nl = dot(s.normal, toward);
        if s.transmission == 0. && nl <= -response.wrap { continue; }
        let incident = dg_incident(dg_lights.sources[source], p, toward, r2);
        if any(incident > vec3(0.)) {
            sum += incident * dg_prepared_response(response, toward, nl);
        }
    }
    return sum;
}
