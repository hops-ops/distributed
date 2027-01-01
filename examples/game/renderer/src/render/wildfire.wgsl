// Finite volumes for an advecting thermal plume and rolling pyroclastic
// cloud. The authority owns combustion. Optical samples do not feed it.
struct WildParcel {
    state: vec4<f32>, // legacy / avalanche / detached smoke / bole, power, state, seed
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

// Integrate a thin reaction surface between ray samples. Retain the folded
// edge at a distance without filling the whole volume with luminous gas.
fn reaction_layer(field:f32, width:f32, last:ptr<function,vec2<f32>>)->f32{
    let here=field*inverseSqrt(field*field+width*width);
    let previous=*last;
    *last=vec2(field,here);
    let slope=abs(field-previous.x);
    let tangent=1./(1.+field*field/(width*width));
    return mix(tangent*sqrt(tangent),
        width*abs(here-previous.y)/max(.00001,slope),smoothstep(0.,.003,slope));
}

fn bole(p:vec3<f32>, src:WildParcel, wind:vec2<f32>, seed:f32, t:f32, last:ptr<function,vec2<f32>>)->vec4<f32>{
    let h=.5+.5*p.y;
    let power=src.state.y;
    let glow=src.state.z;
    let bend=wind*h*(.10+.68*h);
    let q=p.xz-bend;
    let r=length(q);
    if r>.89 || h>.99 {*last=vec2(.7,1.);return vec4(0.);}
    let radial=q/max(r,.001);
    let angle=seed*.73+h*5.8-t*2.6;
    let helix=dot(radial,vec2(cos(angle),sin(angle)));
    let branch=wild_noise(vec3(radial.x*2.14+seed,h*5.33-t*3.05,radial.y*2.14-seed*.43));
    let fold=wild_noise(vec3(q.x*12.7+seed,h*11.3-t*5.2,q.y*12.7)+1.98*branch);
    // Separate streams of gas climb the rough bark. A changing gap
    // between the bright lobes leaves the trunk legible through the fire.
    let ridge=sin(4.1*helix+radial.y*4.3+branch*5.3+h*6.2-t*2.04);
    let boiling=wild_noise(vec3(q.x*19.9-seed,h*19.3-t*7.8,q.y*19.9)+2.6*fold);
    let stream=branch*.45+fold*.34+boiling*.21+.14*ridge;
    let crest=smoothstep(.28,.84,stream);
    let height=(.30+.75*power)*(.31+.77*crest);
    let tip=h/max(height,.001);
    let neck=(.28+.09*power*smoothstep(.08,.6,tip))*(1.-.30*smoothstep(.50,1.,tip));
    let flame_radius=neck+(branch-.50)*(.21+.23*tip)+(fold-.50)*.13+.065*ridge;
    let field=r-flame_radius;
    let sheet=reaction_layer(field,.018+.012*power,last);
    let mantle=smoothstep(-.091,-.043,field)*(1.-smoothstep(-.043,.02,field));
    let lick=smoothstep(.235,.64,stream)*(1.-smoothstep(.59,1.04,tip));
    let reaction=power*lick*smoothstep(.003,.041,h)*(20.8*sheet+3.9*mantle);
    let core=smoothstep(.35,.87,stream*.73+boiling*.27+.16*sheet-.32*h);
    let copper=mix(vec3(.93,.028,.003),vec3(2.6,.33,.024),smoothstep(.21,.65,stream));
    let luminous=mix(copper,vec3(3.4,1.36,.204),core);
    // Glowing fissures remain short, red and close to the bark.
    let bark=p.xz*17.1;
    let crack=wild_noise(vec3(bark.x+seed,p.y*5.4,bark.y-seed));
    let seam=(1.-smoothstep(.008,.039,abs(length(p.xz)-(.223-.043*h))))*
        smoothstep(.60,.88,crack)*(1.-smoothstep(.14,.48,h));
    let live_coals=glow*(1.16+.45*glow)*seam;
    let density=reaction+live_coals;
    let color=(reaction*luminous+live_coals*vec3(1.31,.074,.0065))/max(.0001,density);
    return vec4(color,density);
}

fn wild_lobe(p:vec3<f32>, src:WildParcel, wind:vec2<f32>, seed:f32, t:f32, last:ptr<function,vec2<f32>>)->vec4<f32>{
    let h=.5+.5*p.y;
    let hot=src.state.y;
    let day=climate.sun.w;
    if src.state.x>2.5 {
        return bole(p,src,wind,seed,t,last);
    }
    if src.state.x>1.5 {
        // The proxy and its circulation travel with the detached density.
        // A curved wind history changes its drift without moving the old root.
        let age=src.state.z;
        let direction=wind/max(length(wind),.07);
        let downwind=dot(p.xz,direction);
        let roll=vec2(-direction.y,direction.x)*sin(2.3*downwind-p.y*2.5+seed)*.11;
        let wake=p.xz-direction*(p.y*.18+downwind*(.11+.16*age))-roll;
        let q=vec3(wake.x,p.y*.99,wake.y);
        let radius=length(q);
        if radius>.99 {return vec4(0.);}
        let drift=vec3(.16*t,-.23*t,-.12*t);
        let a=q*(2.58+age*.88)+vec3(seed,seed*.71,-seed*.34)+drift;
        let large=wild_noise(a);
        let curl=wild_noise(a*2.31+vec3(4.8,9.1,-5.5)+1.76*large);
        let fringe=wild_noise(a*4.32-1.12*curl);
        let marbling=.57*large+.31*curl+.12*fringe;
        let edge=1.-smoothstep(.33,.96,radius+(.49-marbling)*.68);
        let lit=max(0.,dot(normalize(q+vec3(.0001)),climate.sun.xyz));
        let high=smoothstep(.09,.91,h);
        let shadow=mix(vec3(.045,.041,.041),vec3(.28,.267,.252),day*(.45+.23*age));
        let rim=mix(vec3(.14,.134,.131),vec3(.63,.60,.54),day);
        let illumination=clamp(lit*.46+high*.27+curl*.25,0.,1.);
        let vapour=src.state.x>2.;
        let silver=mix(vec3(.36,.43,.48),vec3(.94,.97,1.),illumination)*(.3+day*.7);
        let tint=select(mix(shadow,rim,illumination),silver,vapour);
        let cloud=hot*select(3.06,2.53,vapour)*edge*smoothstep(.17,.81,marbling);
        return vec4(tint,cloud);
    }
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
    let sheet=reaction_layer(front,width,last);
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
    let f=hot*(flame*3.03+ember*18.);
    let s=smoke*(2.08+1.74*src.state.z)*(.51+.49*hot);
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
    let wood=src.state.x>2.5;
    let n=select(select(25,12,src.flow.w>17. || src.state.x>.5),select(24,16,src.flow.w>24.),wood);
    let interval=(far-near)/f32(n);
    let wind=src.flow.xy/(3.2+length(src.flow.xy));
    let jitter=fract(52.982*fract(dot(s.clip.xy,vec2(.06711056,.00583715))));
    var transmit=1.;
    var lit=vec3(0.);
    var last=select(vec2(-.4,-1.),vec2(.7,1.),wood);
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
    // A narrow trunk parcel can overlap the player's projected guard
    // while its emitting bark is entirely behind the player.
    let visible=select(clearance,.48+.52*clearance,wood);
    return palette_output(vec4(lit/alpha,alpha*fade*visible));
}
