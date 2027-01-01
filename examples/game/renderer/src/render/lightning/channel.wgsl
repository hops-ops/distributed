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

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let line=lightning_segments[s.instance_index];
    let arrival=mix(line.a.w,line.b.w,s.uv.y);
    let age=discharge.event.y;
    let ray=normalize(s.position-u.camera.xyz);
    let directed=discharge.event.w<0.;
    // The mountains stand behind it, and mist hides where it meets the ground.
    let visible=select(smoothstep(-.015,.065,ray.y),1.,directed);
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
    return palette_output(vec4(color,clamp(profile*intensity,0.,.98)));
}
