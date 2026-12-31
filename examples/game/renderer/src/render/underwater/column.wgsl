struct WaterColumn {
    surface:vec4<f32>, // level, bed, clarity, temperature
    origin:vec4<f32>, // local-to-global periodic XZ, clock, motion
    flow:vec4<f32>, // horizontal current, camera depth, how much of it is the sea
};
@group(1) @binding(1) var<uniform> column:WaterColumn;
fn water_immersion()->f32 {
    return smoothstep(-.045,.072,column.surface.x-u.camera.y);
}
// Ponds and brooks are brown and olive (fresh.wgsl).
fn water_fresh()->f32 {return 1.-smoothstep(.02,.30,column.flow.w);}
fn water_absorption()->vec3<f32> {
    // Longer red wavelengths disappear first. Cold/silty water also
    // removes more of the blue and green light than a clear lagoon.
    let clear=mix(vec3(.57,.23,.15),vec3(.43,.16,.11),column.surface.w);
    let turbid=mix(vec3(1.15,.56,.48),vec3(.96,.49,.43),column.surface.w);
    return mix(mix(turbid,clear,column.surface.z),vec3(.72,.70,1.45),water_fresh());
}
fn water_scatter()->vec3<f32> {
    let cold=mix(vec3(.089,.21,.239),vec3(.037,.25,.39),column.surface.z);
    let warm=mix(vec3(.132,.253,.206),vec3(.024,.385,.50),column.surface.z);
    return mix(mix(cold,warm,column.surface.w),vec3(.135,.145,.062),water_fresh());
}
fn water_light()->f32 {
    let diffuse=smoothstep(-.12,.36,climate.sun.y);
    return (.29+.48*climate.sun.w+.33*diffuse)*(1.-.39*climate.air.x)+.22*climate.moon.w+.55*climate.optics.x;
}
fn water_hash(p:vec2<f32>)->f32 {
    var q=fract(p.xyx*vec3(.1031,.1030,.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}
fn water_world(p:vec2<f32>)->vec2<f32> {
    return p+column.origin.xy;
}
fn water_refracted_sun()->vec3<f32> {
    let sun=normalize(vec3(climate.sun.x,max(.04,climate.sun.y),climate.sun.z));
    return refract(-sun,vec3(0.,1.,0.),1./1.333);
}
