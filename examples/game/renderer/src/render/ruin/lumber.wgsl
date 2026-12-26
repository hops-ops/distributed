// Oak, `q.x` along its grain: colour, and how high it stands. A trunk is made of
// rings around its heart, and what one sees of a timber is a cut through them.
fn oak(q:vec3<f32>,tone:f32,fresh:f32,away:f32)->vec4<f32>{
    let near=1.-smoothstep(2.5,7.,away);
    let mid=1.-smoothstep(9.,26.,away);
    // Each came out of another part of its trunk.
    let heart=vec2(fract(tone*31.7)-.5,fract(tone*17.3)-.5)*.34;
    let sway=vec2(stone_noise(vec3(q.x*.45,tone*40.,3.),60.),stone_noise(vec3(q.x*.45,9.,tone*40.),60.))-.5;
    let r=length(q.yz-heart-.05*sway)+.010*stone_noise(vec3(q.x*.5,q.yz)+tone*7.,420.);
    let ring=fract(r*62.);
    let late=smoothstep(.45,.95,ring)*(1.-smoothstep(.95,1.,ring));
    // Fibres and the checks that opened when it dried.
    let line=vec3(q.x*.030,q.yz);
    let fibre=stone_noise(line+tone*3.,5200.);
    let streak=stone_noise(vec3(q.x*.10,q.yz)+tone*5.,900.);
    let check=smoothstep(.77,.90,stone_noise(vec3(q.x*.050,q.yz)+tone*11.,1500.))*(1.-fresh);
    let warm=mix(vec3(.245,.150,.082),vec3(.360,.235,.130),fract(tone*5.3));
    // Rain and sun turn it grey.
    let grey=mix(vec3(.215,.195,.170),vec3(.345,.320,.285),fract(tone*9.1));
    let worn=clamp(.34+.55*streak+.35*(fract(tone*3.9)-.5),0.,1.);
    var color=mix(warm,grey,worn*.82);
    color=mix(color,vec3(.560,.385,.215)*(.82+.30*fibre),.88*fresh);
    color*=1.-.30*late*mix(.25,1.,near)*mid;
    color*=.80+.24*fibre*near+.26*streak;
    color*=1.-.72*check*mid;
    let relief=(.0022*late+.0016*fibre)*near-.007*check*mid+.010*fresh*stone_noise(vec3(q.x*.12,q.yz),2400.)*mid;
    return vec4(color,relief);
}
// Sawn pine and plywood, and oak that was sawn. `q.x` runs along the grain.
fn lumber(c:Cut,kind:i32)->Finish{
    if kind==2 {
        let wood=oak(c.own,c.tone,c.fresh,c.away);
        let seam=joint(c,.0015);
        return Finish(wood.rgb*(1.-.5*seam),wood.a-.002*seam,vec3(0.),.80,0.);
    }
    let q=c.own;
    let near=fine(c,.012);
    let sway=vec2(stone_noise(vec3(q.x*.35,c.tone*40.,3.),60.),stone_noise(vec3(q.x*.35,9.,c.tone*40.),60.))-.5;
    let heart=vec2(fract(c.tone*31.7)-.5,fract(c.tone*17.3)-.5)*.22;
    var r=length(c.q.yz-heart-.04*sway);
    if kind==9 {r=.4*q.y+.10*stone_noise(vec3(q.x*.25,q.y,3.),130.);}
    let ring=fract(r*select(150.,70.,kind==9));
    let late=smoothstep(.40,.92,ring)*(1.-smoothstep(.92,1.,ring));
    let fibre=stone_noise(vec3(q.x*.03,q.yz),5200.);
    var color=mix(vec3(.640,.450,.255),vec3(.720,.545,.335),fract(c.tone*5.3));
    if kind==9 {color=mix(vec3(.560,.390,.215),vec3(.640,.470,.280),fract(c.tone*5.3));}
    color*=1.-.26*late*near;
    color*=.90+.16*fibre*near;
    let knot=stone_noise(vec3(q.x*.5,q.yz)+c.tone*9.,300.);
    color=mix(color,vec3(.300,.150,.070),.8*smoothstep(.84,.90,knot));
    // The plies along its edges.
    if kind==9 && c.face!=2 {color*=mix(1.,.62,step(.5,fract(c.q.z/.0052))*fine(c,.005));}
    let seam=joint(c,.0012);
    color*=1.-.55*seam;
    color=mix(color,vec3(.760,.590,.370)*(.80+.34*fibre),.8*c.fresh);
    // Outside it turns grey.
    color=mix(color,vec3(.420,.390,.350)*(.8+.3*fibre),.45*(1.-c.inside)*(1.-c.fresh));
    let relief=(.0006*late+.0005*fibre)*near-.002*seam+.008*c.fresh*stone_noise(vec3(q.x*.12,q.yz),2400.);
    return Finish(color,relief,vec3(0.),.74,0.);
}
