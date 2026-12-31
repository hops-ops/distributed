// The paint and motion passes evaluate the same position at each pose.
// Clock components are elapsed seconds and the reduced-motion flag.
fn wingPosition(p:vec3f,bend:f32,stall:f32,clock:vec2f)->vec3f {
    let span=clamp((abs(p.z)-2.1)/3.4,0.,1.);
    let vibration=sin(clock.x*31.+p.z)*stall*(1.-clock.y);
    return p+vec3(0.,span*span*(bend+.064*vibration),0.);
}

fn wiperPower(wet:f32,rpm:f32,reduced:f32)->f32 {
    return smoothstep(.027,.21,wet)*smoothstep(.08,.57,rpm)*(1.-reduced);
}
fn sweepPhase(seconds:f32)->f32 {return seconds*4.952;}

// Each blade segment follows two neighbouring stations on the glass.
// Both shaders bind the same immutable 33 x 25 displacement table.
fn bladePosition(p:vec3f,station:f32,power:f32,phase:f32)->vec3f {
    let fraction=power*16.*(1.-cos(phase));
    let row=min(31u,u32(fraction));
    let a=row*25u+u32(station)-1u;
    let delta=mix(sweepAt(a),sweepAt(a+25u),fraction-f32(row));
    return p+delta*vec3(1.,1.,sign(p.z));
}
