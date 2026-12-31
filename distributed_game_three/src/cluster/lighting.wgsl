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
        let light = dg_lights.sources[dg_source(entry)];
        let delta = light.at - p;
        let r2 = dot(delta, delta);
        if r2 >= light.range * light.range || (light.layers & layers) == 0u { continue; }
        let toward = delta * inverseSqrt(max(r2, .000001));
        let nl = dot(s.normal, toward);
        // Reuse the normalized direction in both one-sided tests and in
        // the emitter profile. A transmitting surface admits its back light.
        if (light.shape == 2u && dot(light.direction, toward) >= 0.) ||
            (s.transmission == 0. && nl <= -response.wrap) { continue; }
        let incident = dg_incident(light, p, toward, r2);
        sum += incident * dg_prepared_response(response, toward, nl);
    }
    return sum;
}
