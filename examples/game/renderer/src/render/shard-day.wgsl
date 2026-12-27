// Crystals under the open sky. Light goes in, bends, crosses clouds and old cracks, and
// comes out by another face. What the clouds scatter the lights of the scene take care
// of; the rest is added here.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn hash3(p:vec3<f32>)->f32{
    var q=fract(p*.1031);
    q+=dot(q,q.zyx+31.32);
    return fract((q.x+q.y)*q.z);
}
fn cloudy3(p:vec3<f32>)->f32{
    let i=floor(p); let f=fract(p); let w=f*f*(3.-2.*f); let e=vec2(0.,1.);
    let a=mix(vec4(hash3(i),hash3(i+e.xyx),hash3(i+e.xxy),hash3(i+e.xyy)),
        vec4(hash3(i+e.yxx),hash3(i+e.yyx),hash3(i+e.yxy),hash3(i+e.yyy)),w.x);
    let b=mix(a.xz,a.yw,w.y);
    return mix(b.x,b.y,w.z);
}
// The room is mirrored in Z.
fn inward(v:vec3<f32>)->vec3<f32>{return v*vec3(1.,1.,-1.);}
var<private> facet:vec3<f32>;
var<private> etched:f32;
var<private> bright:vec3<f32>;
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let g=shard(s);
    let q=s.local_position-g.foot;
    let along=dot(q,g.axis);
    let pixel=max(length(fwidth(q)),1.e-4);
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    if dither<sight_mask(g.foot.xz,g.wide,s.view_position) {discard;}
    let d=inward(normalize(s.position-u.camera.xyz));
    let on=nearest(g,q);
    // The sides grew in steps, one after the other: fine lines across them.
    let flank=1.-smoothstep(.1,.5,abs(dot(on.xyz,g.axis)));
    let steps=along/g.wide*9.+g.phase;
    let seen=smoothstep(.5,.15,pixel*9./g.wide);
    let ridge=cloudy3(vec3(steps,g.phase,dot(q,on.yzx)*1.5/g.wide))-.5;
    let n=normalize(on.xyz+(g.axis*ridge*.22+g.side*(cloudy3(q*5./g.wide)-.5)*.05)*flank*seen);

    let size=max(g.wide,.05);
    let root=exp(-max(along,0.)/(.24*g.tall));
    let deep=mix(vec3(.34,.78,.82),vec3(.47,.20,.70),smoothstep(.3,.7,g.hue));
    let dye=mix(deep,vec3(.92,.92,.92),.85*root);
    let day=climate.solar.rgb*climate.solar.w*sunlit(s.position,inward(on.xyz));

    let bent=refract(d,n,1./1.55);
    let way=leave(g,q,bent);
    let far=q+bent*way.w;
    // Veils: old cracks that healed and kept their bubbles. Each is a sheet across the
    // crystal, so it slides behind the faces as the eye moves.
    var veil=0.;
    for(var k=0;k<5;k++){
        let turn=vec2(g.phase*3.7+f32(k)*2.4,g.phase*1.3+f32(k)*1.9);
        let flat_=normalize(g.axis*(.35+.5*sin(turn.x))+g.side*cos(turn.y)+g.third*sin(turn.y));
        let t=(g.tall*(.12+.17*f32(k))*dot(g.axis,flat_)-dot(q,flat_))/dot(bent,flat_);
        if t<0. || t>way.w {continue;}
        let at=(q+bent*t)/size*vec3(1.3,1.1,1.3)+turn.x;
        let wisp=cloudy3(at)*.6+cloudy3(at*3.1)*.28+cloudy3(at*9.7)*.12;
        veil+=.75*smoothstep(.46,.72,wisp)*(1.-veil);
    }
    let haze=.6*cloudy3(q/size*.9+g.phase)+.4*cloudy3(q/size*2.3-g.phase);
    let milk=clamp(.05+.85*root*(.5+haze)+.30*smoothstep(.4,.8,haze)+.6*veil,0.,1.);
    // Toward the ground lies the milky root, lit from above.
    let rest=.5*overhead(vec3(0.,1.,0.))+.12*day;
    var through=vec3(0.);
    for(var k=0;k<3;k++){
        let index=1.52+f32(k)*.03;
        var out_=refract(bent,-way.xyz,index);
        var from_=far;
        if dot(out_,out_)<.01 {
            // Shut in: once more across, and out by another face.
            let turned=reflect(bent,-way.xyz);
            let next=leave(g,far,turned);
            from_=far+turned*next.w;
            out_=refract(turned,-next.xyz,index);
            if dot(out_,out_)<.01 {out_=reflect(turned,-next.xyz);}
        }
        let open=smoothstep(.05,.35,dot(from_,g.axis)/g.tall);
        let sun=pow(max(dot(inward(out_),climate.sun.xyz),0.),90.);
        through[k]=mix(rest[k],overhead(inward(out_))[k],open)+3.*sun*day[k];
    }
    through*=pow(dye,vec3(.20+.45*way.w/size));

    let facing=max(-dot(d,n),0.);
    let mirror=.045+.955*pow(1.-facing,5.);
    let ray=reflect(inward(d),inward(n));
    // Where two faces meet, the edge is a little worn and gathers light.
    let edge=smoothstep(max(pixel*1.3,.010*size),0.,on.w)*(.25+.75*cloudy3(q*11./size));
    let snow=deposition(s.position).x*smoothstep(.35,.75,n.y+.25*(cloudy3(s.local_position*9.)-.5));
    let soil=smoothstep(.10,.02,along/g.tall+.06*cloudy3(q*14./size));
    let dark=max(1.-climate.sun.w,underground(s.position));
    let pulse=.86+.14*sin(climate.field.x*1.1+g.phase);
    bright=(1.-milk)*(1.-mirror)*through+mirror*(overhead(ray)+gleam(s.position,ray,.05));
    // Sun that has come in anywhere makes all of it glow, and at night it keeps a rest.
    bright+=dye*dye*(day*.10*(1.-.5*milk)+.9*dark*pulse*(.15+veil+.5*haze)*(1.-root*.5));
    bright*=(1.-snow)*(1.-.9*soil);
    facet=n;
    etched=mix(.10+.25*veil*(1.-flank)+.12*flank,.8,max(snow,soil));
    var skin=milk*mix(dye,vec3(.90),.40)*.90+edge*.30;
    skin=mix(skin,vec3(.13,.10,.07),soil);
    return vec4(mix(skin,vec3(.82,.86,.92),snow),1.);
}
