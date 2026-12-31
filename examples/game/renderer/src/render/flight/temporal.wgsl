// The motion pass exposes the immutable table as 32-bit words. It saves
// each pose's changing inputs separately from the live FlightFrame.
fn sweepAt(i:u32)->vec3f {
    let word=i*4u;
    return bitcast<vec3f>(vec3u(deltas[word],deltas[word+1u],deltas[word+2u]));
}

fn deform(p:vec3f,n:vec3f,uv:vec2f)->vec3f {
    let clock=u.custom[0].yz;
    let state=u.custom[1]; // bend, stall, wetness, RPM
    if u32(u.custom[0].x)%2u==1u {
        if uv.y>0. {
            let power=wiperPower(state.z,state.w,clock.y);
            return bladePosition(p,uv.y,power,sweepPhase(clock.x));
        }
    } else if abs(p.z)>2.1 && p.y>2.02 {
        return wingPosition(p,state.x,state.y,clock);
    }
    return p;
}
