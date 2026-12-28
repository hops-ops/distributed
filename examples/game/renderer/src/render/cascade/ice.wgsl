// Blue ice has internal cloudy grains, bright edges and narrow branching
// crevasses. The fractured room mesh supplies the large plate boundaries.
fn ice_hash(p:vec2<f32>)->f32{return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
fn ice_noise(p:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let h=f*f*(3.-2.*f);
    return mix(mix(ice_hash(i),ice_hash(i+vec2(1.,0.)),h.x),mix(ice_hash(i+vec2(0.,1.)),ice_hash(i+1.),h.x),h.y);
}
fn ice_wrap(p:vec2<f32>,period:vec2<f32>)->vec2<f32>{
    return p-floor(p/period)*period;
}
fn ice_field(p:vec2<f32>,period:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let h=f*f*(3.-2.*f);
    return mix(
        mix(ice_hash(ice_wrap(i,period)),ice_hash(ice_wrap(i+vec2(1.,0.),period)),h.x),
        mix(ice_hash(ice_wrap(i+vec2(0.,1.),period)),ice_hash(ice_wrap(i+1.,period)),h.x),
        h.y
    );
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    if uv.x>=1024. {
        let phase=fract(uv.x)*6.283185;
        let t=climate.field.x*2.3+phase;
        let bob=.016*sin(t)+.009*sin(t*.71+phase);
        return p+vec3(.021*sin(t*.55),bob+uv.y*.19*sin(t*.88),.021*cos(t*.67));
    }
    return p;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    if faded(s) {discard;}
    let n=normalize(s.normal);let v=normalize(-s.view_position);
    let glint=pow(clamp(1.-abs(dot(n,v)),0.,1.),2.3);
    let daylight=0.42+0.58*climate.sun.w;
    let is_floe=u.custom[1].w<0.5;
    var grain:f32;
    var fissure:f32;
    var tint:vec3<f32>;
    if is_floe{
        if s.uv.x>=1024. {
            // Loose chips show cloudy white cores and wet blue cleavage.
            grain=.45;
            fissure=0.;
            let snow=mix(vec3(.24,.48,.63),vec3(.75,.85,.89),s.color.x);
            let wet=mix(vec3(.095,.29,.39),vec3(.27,.55,.68),s.color.y);
            tint=mix(snow,wet,select(0.,.72,s.color.z>.5));
        }else if s.color.z>.5 {
            grain=0.50;
            fissure=0.;
            tint=mix(vec3(.055,.19,.29),vec3(.44,.70,.80),s.uv.y);
        }else{
            // Cloudy ice and trapped air span entire connected sheets.
            // Periodic world coordinates preserve the pattern at room cuts
            // and when the floating origin changes.
            let q=s.uv;
            let cloud=ice_field(q*.25,vec2(160.));
            let swirl=ice_field(q*vec2(1.75,1.25)+vec2(cloud*1.4,-cloud*.78),vec2(1120.,800.));
            let detail=1.-smoothstep(13.,38.,length(s.view_position));
            let crystals=mix(.5,ice_field(q*16.+swirl*.82,vec2(10240.)),detail);
            grain=.56*cloud+.31*swirl+.13*crystals;
            let opaque=s.color.y;
            let frozen=smoothstep(.14,.91,grain*.70+opaque*.30);
            let transparent=mix(vec3(.15,.33,.43),vec3(.29,.54,.65),swirl);
            let snowy=mix(vec3(.46,.65,.75),vec3(.75,.88,.92),smoothstep(.23,.86,cloud));
            tint=mix(transparent,snowy,frozen)*(.94+.06*s.color.x);
            tint+=vec3(.085,.11,.13)*smoothstep(.72,.94,crystals)*detail*.30;
            let thread=abs(ice_field(q*vec2(2.5,4.)+vec2(swirl*1.4,cloud*2.3),vec2(1600.,2560.))-.5);
            fissure=(1.-smoothstep(.009,.045,thread))*smoothstep(.42,.78,cloud)*detail*.17;
        }
    }else{
        let q=vec2(s.uv.x*17.,s.uv.y*3.6);
        grain=ice_noise(q)*0.76+ice_noise(q*2.9)*0.24;
        fissure=(1.-smoothstep(0.02,0.1,abs(sin(s.uv.x*87.+grain*2.))))*0.25;
        tint=mix(vec3(0.11,0.39,0.61),vec3(0.73,0.91,0.98),smoothstep(0.08,0.86,grain));
    }
    let bubble=smoothstep(0.86,0.99,grain)*0.16;
    let sheen=select(vec3(.19,.26,.27),vec3(.12,.19,.23),is_floe);
    let glow=tint*daylight+glint*sheen+bubble-fissure*vec3(0.13,0.19,0.22);
    return vec4(max(vec3(0.02),glow),1.);
}
