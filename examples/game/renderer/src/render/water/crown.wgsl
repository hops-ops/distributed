// A sheet of water that something throws up as it falls in: it opens like a crown, grows
// thin, tears, and what is left of it falls back. After the breaking water of wobble-fx,
// https://github.com/dxu/wobble-fx (MIT, Copyright (c) 2026 dxu); here each piece of
// it flies by a formula, so nothing is kept from one frame to the next.
struct Crown {
    at:vec4<f32>,    // where, and for how many seconds
    push:vec4<f32>,  // the way of what fell in, how wide that is, how hard it fell
    seed:vec4<f32>,
}
@group(1) @binding(1) var<storage,read> crowns:array<Crown>;

// How the rim is uneven: broad bows, and the fingers on them.
fn rim(a:f32,seed:f32)->vec2<f32>{
    return vec2(.44*sin(3.*a+seed)+.27*cos(5.*a-seed)+.18*sin(8.*a-3.*seed),
        .55*cos(12.*a-seed)+.36*sin(19.*a+seed)+.14*cos(31.*a+2.*seed));
}
// Seconds since the water of this place left the pool. That at the rim went first.
fn aloft(crown:Crown,uv:vec2<f32>)->f32{
    return crown.at.w-crown.push.w*.16*uv.y*(1.+.14*rim(6.283185*uv.x,crown.seed.x).x);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let crown=crowns[vertex_instance_index];
    let force=crown.push.w;
    let a=6.283185*uv.x;
    let uneven=rim(a,crown.seed.x);
    let t=max(aloft(crown,uv),0.);
    // The lip rolls outward.
    let roll=exp(-9.*uv.y);
    let out=force*(.95+.16*uneven.x+.06*uneven.y+.22*roll);
    let lift=force*2.2*(1.05+.30*uneven.x+.14*uneven.y)*(1.-.65*uv.y-.15*roll);
    let r=.75*crown.push.z+.35*min(crown.at.w,.5)+out*t;
    let side=.16*force*cos(6.*a-crown.seed.x)*t;
    let way=vec2(cos(a),sin(a));
    let flat=way*r+vec2(-way.y,way.x)*side+crown.push.xy*crown.at.w;
    return crown.at.xyz+vec3(flat.x,lift*t-4.905*t*t-.01,flat.y);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let crown=crowns[s.instance_index];
    let force=crown.push.w;let seed=crown.seed.x;
    let a=6.283185*s.uv.x;let v=s.uv.y;
    let across=normalize(cross(dpdx(s.position),dpdy(s.position))+vec3(0.,1.e-9,0.));
    let t=aloft(crown,s.uv);
    // It tears where it is thin, and those places fly along with it.
    let uneven=rim(a,seed);
    let thin=.41*sin(11.*a+11.*v+seed)+.33*sin(17.*a-14.*v-seed)+.28*cos(24.*a+9.*v)+.15*cos(38.*a-23.*v-seed);
    let left=force*(.24+.03*uneven.x+.025*uneven.y+.075*thin+.06*v)-t;
    let edge=min(left/.03,t/.02);
    let wide=max(fwidth(edge),.02);
    if edge<=0. || s.position.y<crown.at.y-.02 {discard;}
    // Where it is torn the water draws together into a bright bead.
    let bead=1.-smoothstep(.1,.45+wide,left/.03);
    let eye=normalize(u.camera.xyz-s.position);
    let q=s.position;
    let wrinkle=sin(q.yzx*63.+q.zxy*19.)+.53*sin(q.zxy*107.-q.xyz*33.);
    var n=normalize(across+.17*wrinkle);
    n*=select(-1.,1.,dot(n,eye)>0.);
    let day=clamp(climate.sun.w+climate.optics.w*.40,.09,1.);
    let mirrored=.09+.75*pow(1.-clamp(dot(n,eye),0.,1.),3.);
    let ray=reflect(-eye,n);
    let sky=mix(mix(vec3(.10,.16,.15),vec3(.45,.62,.72),smoothstep(-.3,.2,ray.y)),vec3(.62,.80,.95),smoothstep(.2,.9,ray.y))*day;
    let sun=climate.solar.rgb*climate.solar.w*smoothstep(0.,.08,climate.sun.y)*(1.-.85*climate.air.x);
    let glint=sun*(1.6*pow(max(dot(ray,climate.sun.xyz),0.),90.)+.10*pow(abs(dot(n,climate.sun.xyz)),2.));
    let color=mix(vec3(.24,.30,.28)*day,sky,clamp(mirrored+.45+.4*bead,0.,1.))+glint+.25*bead*day;
    let near=smoothstep(.12,.5,length(s.view_position))*(1.-smoothstep(20.,30.,length(s.view_position)));
    return palette_output(vec4(color,clamp(.10+mirrored+.65*bead+max(glint.g,0.),0.,.95)*smoothstep(0.,.5*wide,edge)*near));
}
