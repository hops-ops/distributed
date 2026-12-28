// Local rock coordinates keep fissures fixed across changes of room origin.
fn cliff_hash(p:vec2<f32>)->f32{
    let q=fract(vec3(p.xyx)*vec3(0.1031,0.1030,0.0973));
    let h=q+dot(q,q.yzx+33.33);
    return fract((h.x+h.y)*h.z);
}
fn cliff_noise(p:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let w=f*f*(3.-2.*f);
    return mix(mix(cliff_hash(i),cliff_hash(i+vec2(1.,0.)),w.x),mix(cliff_hash(i+vec2(0.,1.)),cliff_hash(i+1.),w.x),w.y);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    if faded(s) {discard;}
    let p=s.local_position;
    let q=p.xz+vec2(.54,-.81)*p.y;
    let moss=.66*cliff_noise(q*2.75)+.34*cliff_noise(q*14.);
    let up=max(s.local_normal.y,0.);
    let frost=max(deposition(s.position).x,u.custom[0].x);
    let pool=u.custom[1].xy;
    let wet=max(climate.haze.w,(1.-smoothstep(-.21,1.46,p.y-u.custom[0].y-moss*.27))*.74);
    let foot=1.-smoothstep(.54,3.48,length(p.xz-pool));
    let shade_rock=base.rgb*(1.-.28*wet)*(1.-.16*foot);
    let growth=smoothstep(.54,.83,moss+.18*up+.08*foot);
    var tint=mix(shade_rock,vec3(.113,.20,.047)*(.57+.62*moss),.80*growth);
    let seam=abs(fract((p.y+.08*q.x+.05*q.y)*2.14+.21*moss)-.5);
    tint*=.82+.18*smoothstep(.01,.042,seam);
    let snow=smoothstep(.08,.61,up+.43*(moss-.4))*smoothstep(.06,.86,frost);
    return vec4(mix(tint,vec3(.69,.79,.86)*(.72+.38*moss),snow),base.a);
}
