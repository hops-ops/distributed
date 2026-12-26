// The sky along a ray that leaves the screen: water mirrors it and the fallen
// star bends it. The caller binds the clouds and the mountain ranges.
fn sea_sky(ray:vec3<f32>,sun:vec3<f32>,moon:vec3<f32>,daylight:f32,night:f32)->vec3<f32> {
    let up=max(0.,ray.y);
    let horizon=climate.haze.rgb;
    let deep_sky=mix(vec3(0.018,0.027,0.075),vec3(0.055,0.24,0.52),daylight);
    let air=mix(horizon*1.38,deep_sky,smoothstep(0.0,0.72,up));
    let sd=max(dot(ray,sun),0.0);
    let beam=clamp(climate.solar.w,0.,1.);
    var color=cloudy(ray,air+aurora(ray,8,.5));
    color+=climate.solar.rgb*(pow(sd,22.)*.14*(.25+.75*beam)+pow(sd,240.)*1.2*beam)*(0.35+0.65*daylight);
    color+=vec3(0.36,0.49,0.88)*pow(max(dot(ray,moon),0.0),1400.)*night*1.2;
    return ranges(ray,color);
}
