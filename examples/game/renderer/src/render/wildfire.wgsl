// Finite volumes for an advecting thermal plume and rolling pyroclastic
// cloud. The authority owns combustion. Optical samples do not feed it.
struct WildParcel {
    state: vec4<f32>, // kind, hot fraction or ash mass, char or basal fraction, seed
    flow: vec4<f32>,  // east, south, seconds, range
}
@group(1) @binding(1) var<storage, read> column: array<WildParcel>;
fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{ return p; }

fn wild_hash(q:vec3<f32>)->f32{
    let p=fract(q*vec3(.1031,.1030,.0973));
    let d=p+dot(p,p.yxz+33.33);
    return fract((d.x+d.y)*d.z);
}

fn wild_noise(q:vec3<f32>)->f32{
    let a=floor(q);
    let f=fract(q);
    let u=f*f*(3.-2.*f);
    let r=mix(wild_hash(a),wild_hash(a+vec3(1.,0.,0.)),u.x);
    let s=mix(wild_hash(a+vec3(0.,1.,0.)),wild_hash(a+vec3(1.,1.,0.)),u.x);
    let t=mix(wild_hash(a+vec3(0.,0.,1.)),wild_hash(a+vec3(1.,0.,1.)),u.x);
    let v=mix(wild_hash(a+vec3(0.,1.,1.)),wild_hash(a+vec3(1.,1.,1.)),u.x);
    return mix(mix(r,s,u.y),mix(t,v,u.y),u.z);
}

fn wild_lobe(p:vec3<f32>, src:WildParcel, wind:vec2<f32>, seed:f32, t:f32, last:ptr<function,vec2<f32>>)->vec4<f32>{
    let h=.5+.5*p.y;
    let hot=src.state.y;
    let day=climate.sun.w;
    if src.state.x>.5 {
        let r=length(p);
        if r>.99{return vec4(0.);}
        let a=p*2.94+vec3(seed,-t*.57,seed*1.71);
        let coarse=wild_noise(a);
        let soot=coarse*.63+.37*wild_noise(a*2.4+vec3(0.,.73*t,0.));
        let n=normalize(p+vec3(.0001));
        let rim=.46+.41*max(0.,dot(n,climate.sun.xyz))+.24*soot;
        let shade=mix(vec3(.034,.025,.031),vec3(.49,.41,.335),smoothstep(.13,.97,h)*rim);
        let smoulder=pow(max(0.,1.-h),2.)*src.state.z*smoothstep(.24,.87,soot);
        let density=hot*4.5*(1.-smoothstep(.42,.97,r+.55*(.53-soot)));
        return vec4(shade*(.38+.73*day)+vec3(1.55,.27,.041)*smoulder,density);
    }

    let pulse=sin(seed+h*11.-t*4.2);
    let curl=vec2(pulse,cos(seed*8.1+h*7.3-t*3.15));
    let bend=wind*h*(.53+.31*h)+curl*h*.21;
    let base=p.xz-bend;
    let radius=length(base);
    if radius>.96 || h>=.998{*last=vec2(-.4,-1.);return vec4(0.);}
    let a=vec3(base.x*3.85+seed,p.y*2.52-t*2.65,base.y*3.85);
    let slow=wild_noise(a*.86);
    let tongue=wild_noise(a*vec3(2.36,1.78,2.36)+vec3(2.,t*.61,13.)+1.48*slow);
    let lace=wild_noise(a*vec3(4.94,3.18,4.94)+vec3(.91,t*.93,12.)+1.7*tongue);
    let swirl=.55*slow+.31*tongue+.14*lace;
    let q=radius-.50*(swirl-.49);
    let rise=h/(.077+.52*hot);
    // Resolve the thin reaction layer on folded tongues even when it
    // falls between two samples of this finite ray. The integral uses
    // the same bounded primitive as the slices of the brazier flame.
    let gas=.73-rise*.72-q*1.35+(tongue-.5)*.53+(lace-.5)*.24;
    let front=gas-.108+.044*(slow-.5);
    let width=mix(.032,.074,smoothstep(8.,23.,src.flow.w));
    let here=front*inverseSqrt(front*front+width*width);
    let previous=*last;
    *last=vec2(front,here);
    let slope=abs(front-previous.x);
    let tangent=1./(1.+front*front/(width*width));
    let sheet=mix(tangent*sqrt(tangent),
        width*abs(here-previous.y)/max(.00001,slope),smoothstep(0.,.003,slope));
    let oxygen=smoothstep(.22,.83,.25*slow+.67*lace+.43*tongue-.22*rise);
    let mantle=smoothstep(.015,.197,gas)*(1.-.72*smoothstep(.26,.62,gas));
    let gate=smoothstep(.0,.048,h)*(1.-smoothstep(.74,1.17,rise))*
        (1.-smoothstep(.54,.93,radius));
    let flame=gate*(sheet*(1.76+2.51*oxygen)+mantle*(.16+.62*oxygen));
    let heat=clamp(.063+.47*oxygen+.30*sheet+.25*mantle+.38*(lace-.44)-.30*rise,0.,1.);
    let edge=mix(vec3(.71,.038,.008),vec3(1.77,.28,.021),smoothstep(.08,.58,heat));
    let fire=mix(edge,vec3(2.38,1.07,.39),smoothstep(.51,.97,heat));
    let cap=1.-smoothstep(.62,1.,h);
    let thick=1.-smoothstep(.06+.23*h,.39+.32*h,q);
    let smoke=cap*thick*smoothstep(.14,.46,h)*smoothstep(.19,.69,swirl);
    let lamp=max(0.,1.-1.72*h)*hot;
    let haze=mix(vec3(.036,.026,.028),vec3(.32,.30,.28),h*day*(swirl+.25))
        +vec3(.44,.103,.02)*lamp;
    // Spent particles rise faster than the smoke. A vertical streak travels
    // in each seeded cell, becoming visible only while it is still hot.
    let grid=vec3(base.x*11.+seed,p.y*3.-t*2.19,base.y*11.);
    let fleck=fract(grid)-.5;
    let ember=smoothstep(.87,.99,wild_hash(floor(grid)))*
        (1.-smoothstep(.052,.21,length(fleck*vec3(1.,.44,1.))))*
        smoothstep(.08,.33,h)*cap*(1.-smoothstep(.36,.70,radius));
    let f=hot*(flame*4.68+ember*18.);
    let s=smoke*(2.45+1.85*src.state.z)*(.54+.49*hot);
    let density=f+s;
    let tint=(haze*s+(fire+vec3(1.9,.43,.02)*ember)*f)/max(.0001,density);
    return vec4(tint,density);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let src=column[u32(u.custom[0].x)];
    let camera=u.camera.xyz-u.model[3].xyz;
    // Translation and positive axis scales only. This also works when
    // the camera has crossed the proxy boundary.
    let eye=camera/vec3(u.model[0].x,u.model[1].y,u.model[2].z);
    let ray=normalize(s.local_position-eye);
    let inv=1./select(-max(abs(ray),vec3(.00001)),max(abs(ray),vec3(.00001)),ray>=vec3(0.));
    let a=(vec3(-1.)-eye)*inv;
    let b=(vec3(1.)-eye)*inv;
    let entry=min(a,b);
    let exit=max(a,b);
    let start=max(max(entry.x,entry.y),entry.z);
    let near=max(0.,start);
    let far=min(min(exit.x,exit.y),exit.z);
    let facing=dot(s.local_normal,ray);
    if far<=near || (start>0. && facing>=0.) || (start<=0. && facing<0.) {discard;}
    let n=select(25,12,src.flow.w>17. || src.state.x>.5);
    let interval=(far-near)/f32(n);
    let wind=src.flow.xy/(3.2+length(src.flow.xy));
    let jitter=fract(52.982*fract(dot(s.clip.xy,vec2(.06711056,.00583715))));
    var transmit=1.;
    var lit=vec3(0.);
    var last=vec2(-.4,-1.);
    for(var i=0;i<n;i++){
        let q=eye+ray*(near+(f32(i)+.14+.72*jitter)*interval);
        let sample=wild_lobe(q,src,wind,src.state.w,src.flow.z,&last);
        let absorb=1.-exp(-sample.a*interval);
        lit+=transmit*sample.rgb*absorb;
        transmit*=1.-absorb;
        if transmit<.02 {break;}
    }
    // Keep a player between the camera and fire legible while the
    // surrounding light and embers remain visible.
    let clearance=select(1.,.28+.72*smoothstep(.51,1.8,length(s.view_position.xy)),
        climate.edge.z>.1 && -s.view_position.z<climate.edge.z+1.3);
    let alpha=1.-transmit;
    let fade=1.-smoothstep(36.,52.,src.flow.w);
    if alpha*fade<.004 {discard;}
    return vec4(lit/alpha,alpha*fade*clearance);
}
