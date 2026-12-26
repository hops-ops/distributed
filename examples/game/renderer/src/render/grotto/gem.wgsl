// Light enters a crystal, crosses it, and leaves at a slightly different angle
// for red, green and blue. That split is the rainbow along the edges. A vertex
// carries the foot of its crystal, its width and length, and its axis; from
// those and the face it hits, a ray finds the way out without a search.
struct Gem{foot:vec3<f32>,axis:vec3<f32>,flat_:vec3<f32>,wide:f32,tall:f32}
fn surroundings(p:vec3<f32>,d:vec3<f32>)->vec3<f32>{
    let top=vec3(shaft_axis(u.custom[1].y),u.custom[1].y).xzy;
    let up=pow(max(dot(d,normalize(top-p)),0.),7.);
    let facets=noise3(d*5.+p*.7);
    let hue=tint(p+d*9.);
    return vec3(.55,.78,1.)*up*(1.2+3.6*u.custom[0].z)+mix(vec3(.02,.025,.05),vec3(.05,.26,.24),smoothstep(.2,-.6,d.y))*(.4+facets*1.5)
        +hue*pow(noise3(d*3.1+p*.4+9.),4.)*2.4+vec3(.9,.95,1.)*pow(facets,9.)*5.;
}
// Metres to the face that a ray from inside leaves by, and that face.
fn leave(g:Gem,q:vec3<f32>,d:vec3<f32>)->vec4<f32>{
    let third=cross(g.axis,g.flat_);
    let up=dot(q,g.axis);
    let rise=dot(d,g.axis);
    var best=vec4(0.,0.,0.,1.e3);
    for(var k=0;k<6;k++){
        let a=f32(k)*TAU/6.;
        let out_=g.flat_*cos(a)+third*sin(a);
        let side=dot(d,out_);
        let gap=g.wide-dot(q,out_);
        if side>1.e-4 && gap/side<best.w {best=vec4(out_,max(gap,0.)/side);}
        // The point: .87 across for every .5 along.
        let slant=.87*side+.5*rise;
        let left=.5*(g.tall-up)-.87*dot(q,out_);
        if slant>1.e-4 && left/slant<best.w {best=vec4((.87*out_+.5*g.axis)*.9965,max(left,0.)/slant);}
    }
    return best;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let p=s.local_position;
    let ray=s.position-u.camera.xyz;
    let away=length(ray);
    let d=inward(ray/away);
    let site=s.color.rgb;
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    if dither<sight_cut(site.xz,s.uv.x*2.5,s.view_position) {discard;}
    var g:Gem;
    g.foot=site;
    g.axis=vec3(s.uv1.x,sign(s.uv.y)*sqrt(max(0.,1.-dot(s.uv1,s.uv1))),s.uv1.y);
    g.wide=s.uv.x;
    g.tall=abs(s.uv.y);
    var n=normalize(cross(dpdx(p),dpdy(p)));
    if dot(n,d)>0. {n=-n;}
    g.flat_=normalize(n-g.axis*dot(n,g.axis));
    let q=p-g.foot;
    let inside=refract(d,n,1./1.5);
    let far=leave(g,q,inside);
    let out_=p+inside*far.w;
    let back=-far.xyz;
    var c=vec3(0.);
    for(var k=0;k<3;k++){
        var bent=refract(inside,back,1.42+f32(k)*.075);
        if dot(bent,bent)<.01 {
            // Shut in: once more across, and out through another face.
            let turned=reflect(inside,back);
            let next=leave(g,out_-g.foot,turned);
            bent=refract(turned,-next.xyz,1.42+f32(k)*.075);
            if dot(bent,bent)<.01 {bent=reflect(turned,-next.xyz);}
        }
        c[k]=surroundings(out_,bent)[k];
    }
    let hue=tint(site);
    let size=max(g.wide/.36,.3);
    let along=dot(q,g.axis)/size;
    // Milky at the root, clear at the point.
    let glass=c*exp(-(1.05-hue)*far.w/size*1.5)*1.7+hue*(.07+.30*exp(-max(along,0.)*1.5));
    let facing=max(dot(-d,n),.22);
    let fresnel=.04+.96*pow(1.-facing,5.);
    var light=mix(glass,surroundings(p,reflect(d,n))*1.3,fresnel)+hue*beam(p)*.8;
    // Light gathers along the edges, where two faces meet.
    let third=cross(g.axis,g.flat_);
    let edge=abs(abs(dot(q,third))-g.wide*.577)/g.wide;
    let pixel=max(fwidth(dot(q,third))/g.wide,.012);
    let shaft=smoothstep(.5,.1,abs(dot(n,g.axis)));
    light+=mix(hue,vec3(1.),.6)*smoothstep(pixel*2.2,0.,edge)*shaft*.55;
    return vec4(cave_haze(light*(.93+.07*sin(climate.field.x*.8+site.x)),away),1.);
}
