// FireyJS wood reaction model, adapted to depth-tested slices and packed
// WebGPU storage buffers. See distributed_game_world/THIRD_PARTY_NOTICES.md.
struct Burner {
    shape:vec4<f32>, // volume dimensions and slice count
    flow:vec4<f32>,  // wind, power and clock speed
    edge:vec4<f32>, body:vec4<f32>, core:vec4<f32>,
    size:vec4<f32>, // span, height, radiance, type
}
@group(1) @binding(1) var<uniform> fire: Burner;
@group(1) @binding(2) var<storage,read> parcels:array<u32>;
@group(1) @binding(3) var<storage,read> eddies:array<u32>;

fn chamber(uv:vec2<f32>,layer:vec3<f32>)->vec3<f32>{
    let right=vec3(u.view[0].x,u.view[1].x,-u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,-u.view[2].y);
    let near=vec3(u.view[0].z,u.view[1].z,-u.view[2].z);
    let span=max(fire.size.x,fire.size.y);
    let lift=fire.size.y*.53;
    if layer.x<1.{return right*uv.x*(span*1.42)+up*(2.*uv.y-1.)*(span*1.42)+vec3(0.,lift*.77,0.);}
    if layer.x>2.{return right*uv.x*1.65+up*(2.*uv.y-1.)*1.65+vec3(0.,lift+1.,0.);}
    return (right*uv.x+up*(2.*uv.y-1.)+near*(2.*layer.y-1.))*span*.86+vec3(0.,lift,0.);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    return p+n.z*chamber(uv,n);
}

fn field_point(i:vec3<i32>)->vec4<f32>{
    let q=vec3<u32>((i+vec3(65536))%64);
    return unpack4x8unorm(eddies[q.x+64u*(q.y+64u*q.z)]);
}
fn eddy_plane(i:vec3<i32>,f:vec2<f32>)->vec4<f32>{
    return mix(mix(field_point(i),field_point(i+vec3(1,0,0)),f.x),
        mix(field_point(i+vec3(0,1,0)),field_point(i+vec3(1,1,0)),f.x),f.y);
}
fn vortex(pos:vec3<f32>)->vec4<f32>{
    let p=fract(pos)*64.-.5;
    let i=vec3<i32>(floor(p));
    let f=fract(p);
    return mix(eddy_plane(i,f.xy),eddy_plane(i+vec3(0,0,1),f.xy),f.z)-.5;
}
fn parcel(i:vec3<i32>)->vec2<f32>{
    let size=vec3<i32>(fire.shape.xyz);
    if any(i<vec3(0)) || any(i>=size){return vec2(0.);}
    let j=u32(i.x+size.x*(i.y+size.y*i.z));
    let d=unpack4x8unorm(parcels[j/2u]);
    return select(d.xy,d.zw,(j&1u)==1u);
}
fn fuel_plane(i:vec3<i32>,f:vec2<f32>)->vec2<f32>{
    return mix(mix(parcel(i),parcel(i+vec3(1,0,0)),f.x),
        mix(parcel(i+vec3(0,1,0)),parcel(i+vec3(1,1,0)),f.x),f.y);
}
fn sample_fuel(q:vec3<f32>)->vec2<f32>{
    let p=q*fire.shape.xyz-.5;
    let i=vec3<i32>(floor(p));
    let f=fract(p);
    return mix(fuel_plane(i,f.xy),fuel_plane(i+vec3(0,0,1),f.xy),f.z);
}

// Integrate a thin luminous layer across the change in mixture, including
// sheets entirely between two view samples. Each slice covers three steps.
fn flame_volume(point:vec3<f32>,phase:f32,t:f32,weather:vec4<f32>)->vec4<f32>{
    let step=.86*max(fire.size.x,fire.size.y)*2./fire.shape.w;
    let depth=vec3(u.view[0].z,u.view[1].z,-u.view[2].z)*step;
    var last=vec4(-.25,-1.,0.,.0);
    var emission=vec3(.0);
    var alpha=0.;
    for(var i=0;i<=3;i++){
        let p=point+depth*(f32(i)/3.-.5);
        let v=p.y/fire.size.y;
        let tilt=weather.xy*v*v*.43;
        let xz=(p.xz-tilt)/fire.size.x*1.64;
        if v<-.02 || v>1. || dot(xz,xz)>1.05 {last=vec4(-.25,-1.,0.,.0); continue;}
        let age=(sqrt(.5329+5.*max(.0,v))-.73)*.4;
        let adv=vec3(xz.x*.391,(age-t)*.582,xz.y*.391)+phase*vec3(1.,.253,.831);
        let roll=vortex(adv+vec3(.031*t,0.,-.023*t));
        let curl=vortex(adv*vec3(2.417,1.72,2.417)+roll.zwy*.255);
        let folds=vortex(adv*vec3(4.67,2.487,4.67)+curl.zyx*.149+roll.xyz*.28);
        let chimney=smoothstep(.204,.872,v);
        let shear=.428+1.049*smoothstep(.022,.49,v);
        let warp=(roll.xyz*.341+curl.zxy*.139+folds.zxy*.041)*shear;
        var q=vec3(.5+xz.x*.5,v,.5+xz.y*.5)+warp*vec3(1.,.613,1.);
        q.x+=sin(phase*3.1+(age-t)*7.61)*v*.042;
        q.z+=cos(phase*1.72+(age-t)*6.37)*v*.043;
        q.y=max(.008,q.y);
        let fuel=sample_fuel(q);
        let gas=fuel.r*(1.+.937*curl.w+.519*folds.w+.47*roll.w);
        let oxygen=fuel.g+.257*roll.w+.126*curl.y+.071*folds.x;
        let gate=smoothstep(.0,.072,v+.027*curl.x)*(1.-smoothstep(.786,.985,v))*(1.-smoothstep(.729,.989,length(xz)));
        let shallow=smoothstep(-.19,.25,.78*curl.w+.31*folds.w-.74*roll.y);
        let front=gas-(.155+.093*v+.059*roll.z+chimney*(.071-.054*shallow));
        let band=.019+.007*smoothstep(.076,.65,v);
        let here=front*inverseSqrt(front*front+band*band);
        let prev=last;
        last=vec4(front,here,gas,oxygen);
        if i==0 {continue;}
        let slope=abs(front-prev.x);
        let tangent=1./(1.+front*front/(band*band));
        let sheet=mix(tangent*sqrt(tangent),band*abs(here-prev.y)/max(.00001,slope),
            smoothstep(.0,.002,slope))*smoothstep(.002,.059,max(gas,prev.z));
        let local_gas=.5*(gas+prev.z);
        let fresh=.5*(oxygen+prev.w);
        let flash=smoothstep(.478,.957,fresh+.582*curl.x+.47*roll.w+.097*folds.x-.064*v-.092*chimney);
        let reactive=smoothstep(.023,.224,local_gas-.11*v);
        let rich=smoothstep(.25,.579,local_gas);
        let corona=1.-smoothstep(.013,.133,abs(local_gas-.39-.11*roll.y));
        let mantle=reactive*(1.-.71*smoothstep(.541,.749,local_gas));
        let bright=mantle*(.011+.107*flash)+corona*(.043+.078*flash);
        let density=gate*(sheet*(1.29+4.76*flash)+bright)*(1.-chimney*(.719-.339*shallow));
        let heat=clamp(.063+.153*reactive+.171*rich+.215*sheet+.187*corona+.589*flash-.229*v+.371*curl.z-.115*chimney,0.,1.);
        let color=mix(mix(fire.edge.xyz,fire.body.xyz,smoothstep(.05,.52,heat)),fire.core.xyz,smoothstep(.46,.92,heat));
        let cover=1.-exp(-density*1.83*fire.flow.z*weather.z);
        emission=mix(emission,color,cover);
        alpha+=cover*(1.-alpha);
    }
    return vec4(1.-exp(-emission/max(alpha,.0001)*.86),alpha);
}
fn plume(uv:vec2<f32>,phase:f32,t:f32,weather:vec4<f32>)->vec4<f32>{
    let right=vec2(u.view[0].x,-u.view[2].x);
    let p=vec2(uv.x,uv.y*2.-1.)*1.65+vec2(.0,1.);
    let wind=dot(right,weather.xy);
    let bent=p.x-.38*wind*p.y*p.y;
    let smoke=vortex(vec3(bent*.39,(p.y-t*.67)*.32,phase));
    let width=.20+.19*max(.0,p.y);
    let trail=exp(-pow(abs(bent+smoke.y*.91)/width,2.))*smoothstep(.30,1.0,p.y)*(1.-smoothstep(1.2,2.55,p.y));
    let opacity=fire.edge.w*.26*trail*clamp(.48+smoke.w*1.95,0.,1.);
    var sparks=0.;
    for(var i=0;i<17;i++){
        let seed=fract(phase*.272+f32(i)*.618033);
        let age=fract(t*(.51+.29*seed)+seed*8.71);
        let y=age*(1.1+seed*.93)-.19;
        let x=.29*sin(seed*86.)+.18*sin(3.*t+7.*age+seed*19.)*age+wind*y*y*.38;
        let d=length((p-vec2(x,y))*vec2(1.,.40));
        sparks+=exp(-d*d*26000.)*(1.-age);
    }
    let glow=clamp(sparks*fire.body.w*1.24,.0,1.);
    let soot=mix(vec3(.047,.055,.071),vec3(.24,.21,.20),climate.sun.w);
    return vec4(mix(soot,1.-exp(-fire.body.xyz),smoothstep(.0,.41,glow)),opacity+glow);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    if fire.flow.z<.001 {discard;}
    let delta=chamber(s.uv,s.color.xyz);
    let site=s.local_position.xz-s.color.z*delta.xz;
    let mask=sight_mask(site,max(.35,(s.color.z-.34)/(1.78*.68)),s.view_position);
    if mask>.999 {discard;}
    let phase=fract(s.color.x)*10.;
    let weather=u.custom[u32(clamp(round(s.uv1.x),0.,15.))];
    let t=climate.field.x*fire.flow.w;
    var flame=vec4(.0);
    var hides=0.;
    if s.color.x<1.{
        let d=length(vec2(s.uv.x,s.uv.y*2.-1.));
        let intensity=weather.z*fire.core.w*fire.flow.z*(.43+.039*sin(phase+8.*t));
        flame=vec4(1.-exp(-fire.body.xyz*.51),exp(-6.8*d*d)*intensity);
    }else if s.color.x>2.{
        flame=plume(s.uv,phase,t,weather);
        flame.a*=fire.flow.z*weather.z;
        hides=1.;
    }else{
        flame=flame_volume(delta,phase,t,weather);
        // The sky by day would bleach it.
        hides=mix(.40,.78,climate.sun.w);
    }
    if flame.a<.002 {discard;}
    // Fire adds its light to what is behind it, of which the soot in it hides little.
    let much=flame.a*(1.-mask);
    return vec4(flame.rgb*much,much*hides);
}
