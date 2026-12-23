// A stepped leader from the CPU channel. The segment endpoint join uses the
// preceding and following connected tangents, avoiding gaps at sub-pixel bends.
struct ChannelSegment {
    a:vec4<f32>, // local world position, descending leader arrival
    b:vec4<f32>,
    profile:vec4<f32>, // power, branch generation
}
struct Discharge {
    offset:vec4<f32>, // original observer minus current rebase, leader
    stroke:vec4<f32>, // bolt, return, afterglow, impact
    event:vec4<f32>, // segment count, age, cloud height, strength
}
@group(1) @binding(1) var<uniform> discharge:Discharge;
@group(1) @binding(2) var<storage,read> cloud_pages:array<u32>;
@group(1) @binding(3) var<storage,read> lightning_segments:array<ChannelSegment>;

fn side_of(axis:vec3<f32>,eye:vec3<f32>)->vec3<f32>{
    let side=cross(eye,axis);
    if length(side)<.00001{return vec3(u.view[0].x,u.view[1].x,u.view[2].x);}
    return normalize(side);
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let index=vertex_instance_index;
    let line=lightning_segments[index];
    let a=line.a.xyz+discharge.offset.xyz;
    let b=line.b.xyz+discharge.offset.xyz;
    let at=mix(a,b,uv.y);
    let eye=normalize(u.camera.xyz-at);
    let side=side_of(b-a,eye);
    var adjacent=side;
    if uv.y<.5 && index>0u {
        let prev=lightning_segments[index-1u];
        if prev.profile.y==line.profile.y && distance(prev.b.xyz,line.a.xyz)<.00001 {
            adjacent=side_of(prev.b.xyz-prev.a.xyz,eye);
        }
    }
    if uv.y>.5 && index+1u<u32(discharge.event.x) {
        let next=lightning_segments[index+1u];
        if next.profile.y==line.profile.y && distance(next.a.xyz,line.b.xyz)<.00001 {
            adjacent=side_of(next.b.xyz-next.a.xyz,eye);
        }
    }
    let sum=side+adjacent;
    var joined=side;
    if length(sum)>.01 { joined=normalize(sum); }
    let miter=1./max(.46,dot(joined,side));
    // A metre-scale core with an angular ionization halo remains visible at
    // the real 420–2010 m lightning distances without screen-space anchoring.
    let distance_to_eye=distance(at,u.camera.xyz);
    let directed=discharge.event.w<0.;
    let width=select(.34+distance_to_eye*.0055,.10+distance_to_eye*.0035,directed)
        *mix(.36,1.,sqrt(line.profile.x))*pow(.76,line.profile.y);
    return at+joined*uv.x*width*miter;
}

// Same horizon profile as the sky dome's ridges(). The procedural hills are
// drawn in the background shader and have no physical depth attachment.
fn bolt_hash(p:vec2<f32>)->f32 {
    var a=fract(p.xyx*vec3(.1031,.1030,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
fn bolt_noise(p:vec2<f32>)->f32 {
    let i=floor(p);let f=fract(p);let h=f*f*(3.-2.*f);
    return mix(mix(bolt_hash(i),bolt_hash(i+vec2(1.,0.)),h.x),mix(bolt_hash(i+vec2(0.,1.)),bolt_hash(i+vec2(1.)),h.x),h.y);
}
fn bolt_billow(p:vec2<f32>)->f32 {
    let q=mat2x2<f32>(1.64,1.27,-1.27,1.64);
    let b=q*p;let c=q*b;let d=q*c;
    return .51*bolt_noise(p)+.255*bolt_noise(b)+.134*bolt_noise(c)+.067*bolt_noise(d)+.034*bolt_noise(q*d);
}
fn mountain_visibility(ray:vec3<f32>,distance_to_channel:f32)->f32 {
    if ray.y>.34{return 1.;}
    let p=ray.xz/max(length(ray.xz),.001);
    let valley=1.-smoothstep(.89,1.,dot(p,normalize(vec2(.04,-1.))));
    var ridge=0.;
    for(var i=0;i<3;i++){
        let t=f32(i);
        let q=p*(2.45+t*.95)+vec2(68.+t*7.,191.+t*103.);
        let mass=bolt_noise(q);let spur=bolt_billow(q*2.63);let spur2=bolt_noise(q*15.);
        let relief=mass*.53+spur*.44+spur2*.03;
        let height=((.003+.266*relief)*(.54+.76*valley)-.042*t+(.009-.002*t)*bolt_noise(q*36.));
        ridge=max(ridge,height);
    }
    // The procedural mountain profiles are a distant backdrop. The closer
    // strikes remain in front of that backdrop; only far channels can be
    // hidden by its ridges. Low-lying ground contacts disappear into mist.
    let behind=smoothstep(1750.,2300.,distance_to_channel);
    return smoothstep(-.015,.065,ray.y)*mix(1.,smoothstep(ridge-.0016,ridge+.003,ray.y),behind);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let line=lightning_segments[s.instance_index];
    let arrival=mix(line.a.w,line.b.w,s.uv.y);
    let age=discharge.event.y;
    let ray=normalize(s.position-u.camera.xyz);
    let directed=discharge.event.w<0.;
    let visible=select(mountain_visibility(ray,distance(s.position,u.camera.xyz)),1.,directed);
    let cloud=cloud_sample(ray);
    // The root starts inside the actual cloud layer. The below-cloud path
    // remains sharp while cloud-embedded branches are scattered and muted.
    let height=mix(line.a.y,line.b.y,s.uv.y);
    let cloud_bottom=select(255.,discharge.event.z*.74,directed);
    let in_cloud=smoothstep(cloud_bottom,discharge.event.z+20.,height)*cloud.a;
    let extinction=(1.-.70*in_cloud)*(.84+.16*smoothstep(0.,.4,ray.y));
    let order=line.profile.y;
    let power=line.profile.x*pow(.64,order);
    let travel=smoothstep(arrival-.018,arrival+.004,discharge.offset.w);
    let head=exp(-pow((arrival-discharge.offset.w)/.019,2.));
    let leader=select(1.,travel*(.38+.62*head),age<0.);
    let returned=select(1.,smoothstep(1.-arrival-.035,1.-arrival+.025,age/.006),age>=0. && age<.008);
    let ion=discharge.stroke.x*power*leader*returned;
    let flash=discharge.stroke.y;
    let x=abs(s.uv.x);
    // A fine white-hot discharge core, blue-violet corona and softly feathered
    // outer ionized channel. Falloff scales with each successive fork order.
    let core=exp(-pow(x/(.092+.075*flash),2.))*1.05;
    let inner=exp(-pow(x/.32,2.))*.39;
    let halo=exp(-pow(x/.66,2.))*.115*(.5+.5*flash);
    let profile=(core+inner+halo)*(1.-smoothstep(.75,1.,x));
    let color=mix(vec3(.37,.57,1.05),vec3(1.8,2.1,2.45),clamp(core*1.35+flash*.27,0.,1.));
    let intensity=ion*(.88+.38*flash)*visible*extinction;
    return vec4(color,clamp(profile*intensity,0.,.98));
}
