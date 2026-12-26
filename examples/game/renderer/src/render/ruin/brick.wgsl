// Fired bricks in mortar, and concrete. Half of each joint belongs to the brick
// on either side. Paint 1 is a darker, vitrified one.
fn brick(c:Cut,kind:i32)->Finish{
    let q=c.own;
    let sand=stone_noise(q,2600.);
    let clump=stone_noise(q,520.);
    if kind==6 {
        var color=mix(vec3(.400,.395,.380),vec3(.520,.510,.490),.5*stone_noise(q,110.)+.3*clump+.2*c.tone);
        let hole=smoothstep(.80,.88,stone_noise(q,1300.))*fine(c,.012);
        color*=1.-.35*hole;
        let stone=smoothstep(.45,.62,stone_noise(q,1100.));
        color=mix(color,mix(vec3(.46,.44,.41),vec3(.30,.29,.28),stone),.8*c.fresh);
        let seam=joint(c,.002);
        color*=1.-.4*seam*(1.-c.fresh);
        return Finish(color,-.003*hole-.003*seam+c.fresh*.014*stone,vec3(0.),.92,0.);
    }
    // From orange over red to plum, as the kiln had it.
    var color=mix(vec3(.430,.165,.090),vec3(.330,.105,.070),fract(c.tone*5.3));
    color=mix(color,vec3(.500,.235,.130),step(.80,fract(c.tone*9.7)));
    color=mix(color,vec3(.180,.085,.085),step(.90,fract(c.tone*13.1)));
    if c.paint==1 {color=mix(color,vec3(.120,.070,.080),.75);}
    color*=.78+.30*clump+.16*sand;
    let speck=smoothstep(.76,.86,stone_noise(q,1900.))*fine(c,.01);
    color=mix(color,color*.45,speck);
    var relief=.0016*sand+.0014*clump-.0015*speck;
    // Mortar, struck a little back.
    let line=joint(c,.0050+.0012*(clump-.5))*(1.-c.fresh);
    let lime=mix(vec3(.420,.395,.350),vec3(.560,.535,.480),.6*sand+.4*stone_noise(q,160.));
    color=mix(color,lime,line);
    relief-=.0060*line;
    let core=vec3(.470,.190,.105)*(.76+.42*sand);
    color=mix(color,core,.9*c.fresh);
    relief+=c.fresh*(.008*clump+.004*sand);
    return Finish(color,relief,vec3(0.),.90,0.);
}
