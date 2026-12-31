// The sky along a ray that leaves the screen: water mirrors it and the fallen
// star bends it.
fn sea_sky(ray:vec3<f32>,sun:vec3<f32>,moon:vec3<f32>,daylight:f32,night:f32)->vec3<f32> {
    let sd=max(dot(ray,sun),0.0);
    let beam=clamp(climate.solar.w,0.,1.);
    var light=air(ray)+linear(aurora(ray,8,.5));
    light+=climate.solar.rgb*(pow(sd,60.)*.3+pow(sd,900.)*6.)*beam;
    light+=vec3(.13,.24,.77)*pow(max(dot(ray,moon),0.0),1400.)*night*1.4;
    return sky_output(ranges(ray,cloudy(ray,light)));
}
