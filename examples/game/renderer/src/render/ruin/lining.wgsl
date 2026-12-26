// What is on and in the walls of a house: plasterboard and glass wool.
fn lining(c:Cut,kind:i32)->Finish{
    let q=c.own;
    if kind==11 {
        let fluff=stone_noise(q,900.);
        let hair=stone_noise(vec3(q.x*.3,q.yz),3800.);
        let color=mix(vec3(.780,.440,.480),vec3(.900,.640,.640),.6*fluff+.4*hair);
        return Finish(color*(.75+.35*fluff),.022*fluff+.004*hair,vec3(0.),1.,0.);
    }
    let paper=stone_noise(q,3000.);
    var color=vec3(.780,.765,.730)*(.97+.05*paper);
    // Tape and filler over the joints.
    let tape=1.-smoothstep(.055,.075,c.edge);
    color=mix(color,vec3(.830,.820,.790),.5*tape);
    // Bare gypsum with torn paper at its rim.
    let chalk=stone_noise(q,1700.);
    color=mix(color,vec3(.860,.850,.830)*(.86+.18*chalk),c.fresh);
    let relief=.0002*paper+c.fresh*(.006*chalk+.004*stone_noise(q,600.));
    return Finish(color,relief,vec3(0.),mix(.88,.98,c.fresh),0.);
}
