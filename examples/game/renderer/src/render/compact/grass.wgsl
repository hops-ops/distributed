// Blades, wind, imprint bending and flowers still come from the normal
// growth pass. Approximate the transmitted light in one diffuse lobe.
fn shade(s:VertexOut,base:vec4f)->vec4f {
    let t=saturate(s.uv.y);
    let day=climate.sun.w;
    let light=mix(vec3f(.05,.085,.14),vec3f(.48,.61,.68),day);
    let sun=climate.solar.rgb*climate.solar.w;
    let beam=.36+.62*abs(dot(s.local_normal,climate.sun.xyz));
    let tip=select(mix(vec3f(.54,.68,.53),vec3f(1.32,1.25,.92),t),vec3f(1.),s.color.a<0.);
    let lit=s.color.rgb*tip*(light+beam*sun)*(.16+.58*smoothstep(.0,.72,t));
    let fog=smoothstep(climate.fog.x,climate.fog.y,-s.view_position.z);
    return vec4f(mix(climate.land.rgb,sqrt(max(lit,vec3f(0.))),(1.-fog)*ground_present(s.position)),1.);
}
