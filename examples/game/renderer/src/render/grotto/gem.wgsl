// Light enters a crystal, crosses it, and leaves at a slightly different angle
// for red, green and blue. That split is the rainbow along the edges.
fn surroundings(p:vec3<f32>,d:vec3<f32>)->vec3<f32>{
    let top=vec3(shaft_axis(u.custom[1].y),u.custom[1].y).xzy;
    let up=pow(max(dot(d,normalize(top-p)),0.),7.);
    let facets=noise3(d*5.+p*.7);
    let hue=tint(p+d*9.);
    return vec3(.55,.78,1.)*up*(1.2+3.6*u.custom[0].z)+mix(vec3(.02,.025,.05),vec3(.05,.26,.24),smoothstep(.2,-.6,d.y))*(.4+facets*1.5)
        +hue*pow(noise3(d*3.1+p*.4+9.),4.)*2.4+vec3(.9,.95,1.)*pow(facets,9.)*5.;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let p=s.local_position;
    let ray=s.position-u.camera.xyz;
    let away=length(ray);
    let d=inward(ray/away);
    let g=shard(s);
    let site=g.foot;
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    if dither<sight_cut(site.xz,g.wide*2.5,s.view_position) {discard;}
    let q=p-g.foot;
    let on=nearest(g,q);
    let n=on.xyz;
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
    let pixel=max(length(fwidth(q))/g.wide,.012);
    light+=mix(hue,vec3(1.),.6)*smoothstep(pixel*2.2,0.,on.w/g.wide)*.55;
    return palette_output(vec4(cave_haze(light*(.93+.07*sin(climate.field.x*.8+site.x)),away),1.));
}
