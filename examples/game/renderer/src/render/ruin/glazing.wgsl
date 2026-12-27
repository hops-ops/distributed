// Window glass and wrought iron.
fn glazing(c:Cut,kind:i32)->Finish{
    let q=c.own;
    if kind==12 {
        let edge=joint(c,.004);
        return Finish(mix(vec3(.060,.085,.090),vec3(.250,.420,.380),max(edge,c.fresh)),0.,vec3(0.),.04,0.);
    }
    let rust=smoothstep(.45,.70,.6*stone_noise(q,220.)+.4*stone_noise(q,1100.));
    let color=mix(vec3(.130,.130,.135),vec3(.260,.115,.055),rust);
    return Finish(color,.0014*stone_noise(q,1300.),vec3(0.),mix(.48,.92,rust),.85*(1.-rust));
}
