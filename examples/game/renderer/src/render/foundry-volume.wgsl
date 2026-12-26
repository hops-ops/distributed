// Local-space optical integration for the workshop firebox, rocket jet and
// cooling exhaust trail. The mesh is a proxy box, never a visible shell.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}

fn forge_hash(p:vec3<f32>)->f32 {
    return fract(sin(dot(p,vec3(127.1,311.7,74.7)))*43758.5453);
}

fn forge_noise(p:vec3<f32>)->f32 {
    let i=floor(p);
    let f=fract(p);
    let t=f*f*(3.-2.*f);
    let a=mix(forge_hash(i),forge_hash(i+vec3(1.,0.,0.)),t.x);
    let b=mix(forge_hash(i+vec3(0.,1.,0.)),forge_hash(i+vec3(1.,1.,0.)),t.x);
    let c=mix(forge_hash(i+vec3(0.,0.,1.)),forge_hash(i+vec3(1.,0.,1.)),t.x);
    let d=mix(forge_hash(i+vec3(0.,1.,1.)),forge_hash(i+vec3(1.,1.,1.)),t.x);
    return mix(mix(a,b,t.y),mix(c,d,t.y),t.z);
}

fn local_eye()->vec3<f32> {
    // Foundry proxies have only translations, rotations and axis scales.
    // Project the camera through the inverse orthogonal model basis.
    let a=u.model[0].xyz;
    let b=u.model[1].xyz;
    let c=u.model[2].xyz;
    let relative=u.camera.xyz-u.model[3].xyz;
    return vec3(dot(relative,a)/max(dot(a,a),1.e-8),
        dot(relative,b)/max(dot(b,b),1.e-8),
        dot(relative,c)/max(dot(c,c),1.e-8));
}

// Density and radiance per local sample. The nozzle has a brilliant
// shock-cell core, turbulent luminous edges and a cooler expanding tail.
fn forge_field(p:vec3<f32>,mode:f32)->vec4<f32> {
    let n=forge_noise(p*vec3(19.,10.,19.));
    let coarse=forge_noise(p*vec3(7.,4.,7.)+vec3(2.9,0.,4.1));
    let ragged=n*.42+coarse*.58;
    if mode<.5 {
        let h=clamp(-p.y/2.18,0.,1.);
        let radius=(.105+.14*h)*(1.-.77*smoothstep(.74,1.,h));
        let shift=vec2(sin(h*19.),cos(h*23.))*.028*h;
        let q=length(p.xz-shift)/max(.02,radius);
        let cell=.72+.28*sin(6.2831853*(5.6*h+ragged*.32));
        let core=exp(-5.1*q*q)*(.72+.52*cell);
        let skirt=exp(-2.3*q*q)*smoothstep(.16,.76,ragged)*.70;
        let fade=smoothstep(0.,.025,h)*(1.-smoothstep(.72,1.,h));
        let density=(core+skirt)*fade*8.4;
        let cold=vec3(.28,.55,1.22);
        let hot=vec3(2.8,1.62,.38);
        let tail=vec3(1.18,.16,.025);
        let amber=mix(cold,hot,smoothstep(.035,.24,h));
        let pigment=mix(amber,tail,smoothstep(.42,.96,h));
        let brilliant=mix(pigment,vec3(2.8,2.5,1.6),core*.43*cell*(1.-h));
        return vec4(brilliant*(.72+.45*ragged),density);
    }
    if mode<1.5 {
        let r=length(p)/.37;
        let density=(1.-smoothstep(.35,1.,r+(ragged-.5)*.24))
            *smoothstep(.18,.78,ragged)*1.8;
        let smoke=mix(vec3(.23,.22,.20),vec3(.68,.62,.55),ragged);
        return vec4(smoke,density);
    }
    let h=clamp(p.y/.50,0.,1.);
    let radius=.155*(1.-.76*h);
    let shift=vec2(sin(h*13.),cos(h*9.))*.025*h;
    let q=length(p.xz-shift)/max(.015,radius);
    let body=exp(-3.4*q*q)*smoothstep(.12,.78,ragged);
    let density=body*(1.-smoothstep(.65,1.,h))*11.;
    let hot=mix(vec3(2.4,1.07,.12),vec3(1.2,.11,.014),h);
    return vec4(hot*(.78+.35*ragged),density);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32> {
    let mode=u.custom[0].x;
    var low=vec3(-.36,-2.20,-.36);
    var high=vec3(.36,.035,.36);
    if mode>.5 {
        low=vec3(-.39);
        high=vec3(.39);
    }
    if mode>1.5 {
        low=vec3(-.20,-.02,-.20);
        high=vec3(.20,.52,.20);
    }
    let eye=local_eye();
    let ray=normalize(s.local_position-eye);
    let safe=select(-max(abs(ray),vec3(.00001)),max(abs(ray),vec3(.00001)),ray>=vec3(0.));
    let a=(low-eye)/safe;
    let b=(high-eye)/safe;
    let enter=min(a,b);
    let leave=max(a,b);
    let raw_near=max(max(enter.x,enter.y),enter.z);
    let near=max(0.,raw_near);
    let far=min(min(leave.x,leave.y),leave.z);
    if far<=near {discard;}
    // A double-sided proxy handles the room's reflected model coordinates.
    // Integrate each ray once, on its entering face (or exit when inside).
    let facing=dot(s.local_normal,ray);
    if (raw_near>0. && facing>=0.) || (raw_near<=0. && facing<0.) {discard;}
    let interval=(far-near)/28.;
    var scatter=vec3(0.);
    var clear=1.;
    for(var i=0;i<28;i++){
        let q=eye+ray*(near+(f32(i)+.5)*interval);
        let sample=forge_field(q,mode);
        let absorb=1.-exp(-max(0.,sample.a)*interval);
        scatter+=clear*absorb*sample.rgb;
        clear*=1.-absorb;
        if clear<.018 {break;}
    }
    let opacity=1.-clear;
    if opacity<.003 {discard;}
    return vec4(scatter/max(.001,opacity),opacity);
}
