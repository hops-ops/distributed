// Flowstone, dripstone and the walls. What the crystals shed on the rock is
// baked into the vertices; the shader adds the relief that is finer than them,
// the seams of the same crystal that run through the rock, and mica.
fn pebbles(p:vec2<f32>)->vec3<f32>{
    // Loose stones on the floor: slope, and how much stone there is.
    let i=floor(p); let f=p-i;
    var best=vec4(9.,0.,0.,0.);
    for(var k=0;k<9;k++){
        let o=vec2(f32(k%3),f32(k/3))-1.;
        let r=vec2(hash3(vec3(i+o,3.)),hash3(vec3(i+o,7.)));
        let d=o+.2+.6*r-f;
        let far=dot(d,d);
        if far<best.x {best=vec4(far,d,r.x);}
    }
    let wide=.10+.24*fract(best.w*7.3);
    let up=1.-best.x/(wide*wide);
    if up<=0. || best.w<.45 {return vec3(0.);}
    return vec3(best.yz/wide,smoothstep(0.,.25,up));
}
const TURN=mat3x3<f32>(vec3(.36,.48,-.80),vec3(-.80,.60,0.),vec3(.48,.64,.60));
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let p=s.local_position;
    let ray=s.position-u.camera.xyz;
    let away=length(ray);
    let d=inward(ray/away);
    let plain=normalize(s.local_normal);
    let level=smoothstep(.72,.92,plain.y);
    // Cut away what stands between the eye and the hero.
    if plain.y<.6 {
        let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
        if dither<sight_cut(vec2(0.),0.,s.view_position) {discard;}
    }
    let near=1.-smoothstep(14.,40.,away);
    // Each octave on a lattice of its own, turned so that no grid shows.
    let q=TURN*p;
    let a=rough(q*1.7+3.);
    let b=rough((TURN*q)*3.7+1.3*a.x+11.);
    let c=rough(q*9.+5.);
    let fine=rough((TURN*q)*27.);
    // Lumps, with creases between the larger ones.
    let bulge=(a.yzw*1.7*.42*(1.-.75*level)+c.yzw*9.*.022*near)*TURN
        +((b.yzw*3.7*.085*(1.-.5*level)+fine.yzw*27.*.0055*near)*TURN)*TURN;
    var slope=bulge;
    var hollow=.42+.58*smoothstep(.16,.62,.62*a.x+.38*b.x);
    hollow=mix(hollow,1.,.7*level);
    var stones=vec3(0.);
    if level>0. && away<34. {
        stones=pebbles(p.xz*1.7)*level*(1.-smoothstep(20.,34.,away));
        slope+=vec3(stones.x,0.,stones.y)*.75*stones.z;
    }
    let n=normalize(plain-(slope-plain*dot(slope,plain)));

    var bands=noise3(p*vec3(1.1,2.3,1.1))*.55+noise3(p*vec3(2.6,5.1,2.6)+7.)*.30+c.x*.15;
    var stone=mix(vec3(.115,.105,.130),vec3(.36,.31,.31),smoothstep(.18,.80,bands));
    stone=mix(stone,vec3(.21,.21,.24),.6*stones.z)*(.82+.36*fine.x);

    // The lamps are baked for the bare surface. Turn their light with the relief.
    let to=normalize(vec3(u.custom[0].x,u.custom[1].x+3.5,u.custom[0].y)-p);
    let turned=max(.18,1.+1.25*(dot(n,to)-dot(plain,to))+.5*(n.y-plain.y));
    let flicker=.95+.05*sin(climate.field.x*.9+p.x*.3);
    let shed=mix(s.color.rgb,vec3(dot(s.color.rgb,vec3(.33))),.22);
    let lamp=shed*turned*flicker;
    let foot=vec3(u.custom[0].x,u.custom[1].x+.5,u.custom[0].y);
    let sky=vec3(.7,.88,1.);
    var light=lamp*1.35+vec3(.075,.105,.170)
        +sky*(beam(p)*max(n.y,0.)*4.2+u.custom[0].z*.9*max(dot(n,normalize(foot-p)),0.)/(1.+.16*dot(p-foot,p-foot)));
    // Each of the living here stands in the light of the crystals above.
    let hero=length(s.position.xz-climate.wonder.zw);
    light*=1.-.62*level*exp(-hero*hero*3.2);
    var out_=stone*light*hollow+lamp*pow(1.-max(dot(-d,n),0.),4.)*.16*hollow;

    let hue=tint(p+4.*(a.x-.5));
    // Seams of crystal, bright where they come to the surface.
    let vein=noise3(p*vec3(.46,.62,.46)+noise3(p*1.5)*.42+3.);
    let shown=smoothstep(.40,.62,noise3(p*.31+20.))*(1.-level);
    let line=1.-abs(vein*2.-1.);
    let pulse=.78+.22*sin(climate.field.x*.7+p.x*.6+p.y*.4);
    out_+=hue*shown*pulse*(pow(line,52.)*(.55+1.5*c.x)*1.5+pow(line,9.)*.055);
    // Mica: a grain here and there that faces the right way.
    let grain=floor(p*21.);
    let spark=hash3(grain);
    let speck=fract(p*21.)-.5;
    if spark>.984 && away<26. && dot(speck,speck)<.11 {
        let facing=normalize(vec3(hash3(grain+1.),hash3(grain+2.),hash3(grain+3.))-.5);
        out_+=hue*pow(max(dot(facing,-d),0.),6.)*1.3*(1.-smoothstep(12.,26.,away));
    }
    return palette_output(vec4(cave_haze(out_,away),1.));
}
