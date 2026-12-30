// An application may replace dg_incident to model, for example, the dipped
// beam of a headlamp. The query, layer check and surface response are shared.
// Incident light must vanish outside light.range and behind rectangles.
fn dg_local_lighting(s: DgSurface, p: vec3<f32>, eye: vec3<f32>, layers: u32) -> vec3<f32> {
    var sum = vec3(0.);
    let depth_bit = dg_depth_bit(p);
    let list = dg_direct_list(p, depth_bit);
    for (var i = 0u; i < list.count; i++) {
        let entry = dg_entry(list, i);
        if (entry & depth_bit) != 0u { continue; }
        let light = dg_lights.sources[dg_source(entry)];
        if (light.layers & layers) == 0u { continue; }
        let delta = light.at - p;
        let r2 = dot(delta, delta);
        if r2 >= light.range * light.range { continue; }
        let toward = delta * inverseSqrt(max(r2, .000001));
        let incident = dg_incident(light, p, toward, r2);
        if any(incident > vec3(0.)) {
            sum += incident * dg_response(s, eye, toward);
        }
    }
    return sum;
}
