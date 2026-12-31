// A glowing coal breaks into smaller fragments in the updraft. Curve
// endpoints are the two surveyed fuel contacts from the server flight.
struct Brand {
    origin:vec4<f32>, // launch point, elapsed fraction
    landing:vec4<f32>, // landing point, heat
    air:vec4<f32>, // local wind, deterministic scatter, distance
};
@group(1) @binding(1) var<storage,read> brands:array<Brand>;
const FLECKS=7u;

fn trace(b:Brand,p:f32,seed:f32,spread:f32)->vec3<f32>{
    let arc=4.*p*(1.-p);
    let span=distance(b.origin.xz,b.landing.xz);
    let drift=b.air.xy/(5.+length(b.air.xy));
    let swirl=vec2(sin(seed+7.4*p),cos(seed*1.73+10.*p));
    let lift=clamp(.98+.19*span+.4*b.landing.w,.88,3.6);
    let advected=drift*(.46+.33*p)+swirl*(.075+spread*.32);
    return mix(b.origin.xyz,b.landing.xyz,p)
        +vec3(advected.x,lift+spread*.43*sin(4.7*p+seed*1.3),advected.y)*arc;
}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let i=vertex_instance_index;
    let b=brands[i/FLECKS];
    let spread=f32(i%FLECKS)*.166667;
    let seed=b.air.z+spread*113.7;
    let progress=clamp(b.origin.w-spread*.104,0.,1.);
    let at=trace(b,progress,seed,spread);
    let tail=trace(b,max(0.,progress-.026),seed,spread);
    let right=vec3(u.view[0].x,u.view[1].x,u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    let travel=vec2(dot(at-tail,right),dot(at-tail,up));
    let axis=normalize(travel+vec2(0.0003,.0001));
    let glow=.036+.058*b.landing.w*(1.-spread*.5);
    let flicker=.9+.1*sin(seed+progress*54.);
    let size=glow*flicker*min(1.6,.94+b.air.w*.025);
    let offset=vec2(axis.y,-axis.x)*uv.x*size
        +axis*((uv.y*2.-1.)*size+(uv.y-1.)*min(.28,length(travel)));
    return at+right*offset.x+up*offset.y;
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let b=brands[s.instance_index/FLECKS];
    let spread=f32(s.instance_index%FLECKS)*.166667;
    let p=b.origin.w-spread*.104;
    let heat=b.landing.w*(1.-.42*spread)*smoothstep(0.,.084,p)
        *(1.-smoothstep(.82,1.,b.origin.w));
    let q=vec2(s.uv.x,(s.uv.y-.64)*1.76);
    let core=exp(-22.*dot(q,q));
    let halo=exp(-4.7*dot(q,q));
    let spark=mix(vec3(1.45,.105,.01),vec3(3.8,1.45,.31),core*heat);
    let fade=(1.-smoothstep(24.,48.,b.air.w))*(1.-smoothstep(.01,.36,climate.edge.w));
    let alpha=clamp(core*2.6+halo*.54,0.,1.)*heat*fade;
    if alpha<.01 {discard;}
    return palette_output(vec4(spark,alpha));
}
