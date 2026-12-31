// A single height-independent fog pass for the software rasterizer.
// Use the same sky, weather and arrival fades as the streamed rooms.
fn transform_output(c:vec4f)->vec4f {
    let s=fragment_surface;
    let fog=smoothstep(climate.fog.x,climate.fog.y,-s.view_position.z);
    let visibility=(1.-fog)*present(s.position);
    let lit=impact_light(c.rgb,s.position,s.normal,u.view);
    return vec4f(mix(climate.land.rgb,lit,visibility),c.a);
}
