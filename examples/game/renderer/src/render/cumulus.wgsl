// Traces all clouds into a panorama of the sky: how much of the sun and how
// much of the sky reaches them, how thin they are and how much they hide.
// The curved shell follows distributed_game_world::weather::clouds (MIT).
// The layer is a model at a third of its real size: a base at 307 stands for
// clouds at 900 m.
struct SkyFrame {
    conditions:vec4<f32>, // cover, rain, snow, storm
    sun:vec4<f32>,
    output:vec4<f32>,
    front:vec4<f32>, // relative XZ, half width, strength
    heading:vec4<f32>, // heading XZ, peak rain, lowered cloud base
    observer:vec4<f32>, // eye altitude, storm vertical displacement, rotating-deck angle, live lattice
    vortex:vec4<f32>, // rotating deck XZ, radius, weight
    art:vec4<f32>, // profile, across XZ, spacing
    art_pos:vec4<f32>, // periodic observer across/along, seed, clock
    strata:vec4<f32>, // development, alignment, shelf, cirrus
    aloft:vec4<f32>, // ripples, stratus, live storm along/across grain phase
    drift:array<vec4<f32>,6>, // where the observer stands in the noise of each period (sky_model.rs), cycles in a metre
    volume:vec4<f32>, // optical density, depth (m), reciprocal depth, cinematic
}
@group(0) @binding(0) var<uniform> sky:SkyFrame;
@group(0) @binding(1) var<storage,read_write> panorama:array<u32>;
@group(1) @binding(0) var grain_map:texture_2d<f32>;
@group(1) @binding(1) var grain_sampler:sampler;

fn layer(p:vec2<f32>,i:f32)->vec2<f32>{
    let k=i-floor(i/48.)*48.;
    let tile=vec2(k-8.*floor(k/8.),floor(k/8.));
    let uv=(tile*50.+p+1.)/vec2(400.,300.);
    return textureSampleLevel(grain_map,grain_sampler,uv,0.).rg;
}

fn grain(pos:vec3<f32>)->vec2<f32>{
    let p=fract(pos)*48.;
    let z=p.z-.5;
    return mix(layer(p.xy,floor(z)),layer(p.xy,floor(z)+1.),fract(z));
}

fn authored_hash(p:vec2<f32>)->f32{
    let wrapped=p-floor(p/64.)*64.;
    var q=fract((wrapped.xyx+sky.art_pos.z*319.)*vec3(.1031,.1030,.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}
fn square(x:f32)->f32{return x*x;}
fn ellipse(p:vec2<f32>,r:vec2<f32>)->f32{
    let q=p/r;
    return dot(q,q);
}
// The layered cloudscape's base condensation and seeded grain are retained.
// A bounded macro profile gives the chosen formation a readable silhouette,
// while separate fine erosion preserves natural, volumetric cloud lobes.
fn authored_density(p:vec3<f32>,h:f32,fine:bool)->f32{
    if h<=0. || h>=1. {return 0.;}
    let axis=sky.art.yz;
    let local=vec2(dot(p.xz,axis),dot(p.xz,vec2(axis.y,-axis.x)))/sky.art.w+sky.art_pos.xy;
    let mode=i32(sky.art.x);
    let periodic=local-floor(local/64.)*64.;
    // Advected moisture and shear vary over several cells. Frequencies
    // here and below have an integer number of cycles over the 64-cell wrap.
    let region=grain(vec3(periodic*.078125,.31+sky.art_pos.z));
    let field_warp=(region-.5)*select(.83,.30,mode==3);
    let warped=periodic+field_warp;
    let q=warped-floor(warped/64.)*64.;
    let coarse=grain(vec3(q*.25,h*.72+sky.art_pos.z));
    let lobes=grain(vec3(q*1.25,h*1.57)+vec3(.17,.57,.31));
    let puffs=grain(vec3(q*2.5,h*3.12)+vec3(.56,.18,.73));
    let cell=floor(q);
    var seed=0.;
    var r=vec2(0.);
    if mode==2 || mode==4 {
        seed=authored_hash(cell);
        let jitter=(vec2(authored_hash(cell+vec2(17.,41.)),authored_hash(cell+vec2(49.,11.)))-.5)*.17;
        let turbulence=(coarse-.5)*.072+(lobes-.5)*.071;
        r=fract(q)-.5-jitter+turbulence*select(1.,.35,mode==2);
    }
    let ragged=.62*(lobes.x-.5)+.34*(lobes.y-.5)+.31*(coarse.y-.5)+.32*(puffs.x-.5);
    let base=.105+.082*(coarse.x-.5)+.083*ragged;
    var mass=0.;
    if mode==1 {
        // A broken feeder bank supports several rooted turrets. Dry
        // regions stop at low cumulus while mature cells shear into a
        // diffuse upper canopy downwind. All three layers see the same
        // rolling moisture field, with no per-cell boundary.
        let head=grain(vec3(q*.15625-vec2(.0,.084)*h*h,sky.art_pos.z+.394));
        let fuel=region.y*.56+head.x*.44;
        let energy=smoothstep(.41,.72,fuel+.11*(region.x-.5))*sky.strata.x;
        let u=clamp((h-base)/.78,0.,1.);
        let height=.19+.65*energy+.16*(coarse.y-.5)+.16*(lobes.y-.5);
        let low=smoothstep(base-.042,base+.056,h);
        let top=1.-smoothstep(height-.082,height+.085,h);
        let body=(fuel-.45)*1.6+(head.y-.5)*.65+(coarse.y-.5)*.5;
        let column=body+(coarse.x-.46)*.47+ragged*.58-.16*u;
        let tower=smoothstep(.015,.4,column)*low*top;
        let shelf=(h-.71-.13*energy-.11*(coarse.y-.5))/.112;
        let breadth=body+.13+.29*sky.strata.z+.31*ragged;
        let cap=exp(-shelf*shelf)*smoothstep(.1,.49,breadth)*smoothstep(.31,.85,energy);
        let feeder=.61*smoothstep(-.12,.32,body+.25*(coarse.x-.5)+ragged*.82)
            *exp(-square((h-.167-.085*body)/.095))*low;
        mass=max(tower,max(cap,feeder));
    } else if mode==2 {
        // Stacked stationary-wave lenses. Their soft, streamlined edges
        // remain smooth as the finer cloud grain drifts through the banks.
        let center=r+vec2(.044*sin(seed*12.56),.029*cos(seed*14.));
        let height=.20+.14*(seed-.5);
        let breadth=.58+.46*authored_hash(cell+vec2(23.,37.));
        for(var i=0;i<4;i++){
            let k=f32(i);
            if (i>=2 && seed<.42) || (i==3 && seed<.72) {continue;}
            let mid=height+k*(.167+.034*seed);
            let width=vec2(.22-.023*k,.37-.035*k)*(0.83+.17*sky.aloft.x)*breadth;
            let shape=ellipse(center+vec2(.019*k,-.019*k),width)+square((h-mid)/(.068+.020*seed-.007*k));
            mass=max(mass,(1.-smoothstep(.33,1.15,shape+ragged*.26))*(.92-.10*k)*(.83+.17*sky.aloft.y));
        }
        mass*=smoothstep(.24,.51,seed*.68+region.x*.32);
    } else if mode==3 {
        // Condensed boundary-layer streets aligned with the prevailing
        // wind, broken into soft puffs so parallel gaps remain legible.
        let row=floor(q.x);
        let row_seed=authored_hash(vec2(row,5.));
        let along=q.y+row_seed;
        let cross=fract(q.x)-.5+(.13-.055*sky.strata.y)*sin(q.y*1.5707963+row_seed*6.283);
        let supply=grain(vec3(row*.25,along*.1875,sky.art_pos.z+.513));
        let stream=supply.x*.6+region.y*.4;
        let width=mix(.34,.245,sky.strata.y)+.16*(stream-.5)+.18*(coarse.x-.46);
        let distance=abs(cross+.1*(lobes.y-.5))/max(.09,width);
        let top=.28+.33*(stream-.46)+.27*(coarse.y-.5)+.09*ragged;
        let bounds=smoothstep(base-.042,base+.045,h)*(1.-smoothstep(top-.11,top+.075,h));
        let body=stream*1.57+.53*(coarse.x-.46)+.62*ragged-.53*distance*distance;
        mass=smoothstep(.35,.89,body)*bounds*(1.-smoothstep(.40,.5,abs(fract(q.x)-.5)));
    } else {
        // Synoptic spiral: a clear eye, curved cloud bands and a higher
        // convective ring. The seeded cell rotates slowly in place while
        // the entire pattern follows world-space wind advection.
        let distance_to_eye=length(r);
        let angle=atan2(r.y,r.x);
        let arm=angle*3.+distance_to_eye*28.-sky.art_pos.w*.07516506+seed*6.283;
        let wave=.5+.5*cos(arm+.72*ragged);
        let ribbon=smoothstep(.37,.85,wave+.17*ragged+.10*(coarse.x-.5));
        let ring=smoothstep(.07,.16,distance_to_eye)*(1.-smoothstep(.35,.46,distance_to_eye));
        let center=.28+.24*ribbon+.06*sin(arm+.9);
        let thickness=.19+.14*sky.strata.z*ribbon;
        let deck=(1.-smoothstep(.28,1.,abs(h-center)/thickness))*ring;
        let eye_wall=exp(-square((distance_to_eye-.18)/.068))*exp(-square((h-.57)/.24));
        mass=max(deck*(.10+.90*ribbon),eye_wall*.66);
        mass*=1.-smoothstep(.36,.49,distance_to_eye);
        mass*=smoothstep(.08,.25,seed)*(.61+.39*coarse.y);
    }
    if mode==2 || mode==4 {
        let edge=abs(fract(q)-.5);
        mass*=1.-smoothstep(.41,.5,max(edge.x,edge.y));
    }
    // Density decays across the painted macro volumes. Keep only modest
    // erosion on lenticular lenses; towers and streets have puffier edges.
    let veil=exp(-square((h-.87)/.055))*smoothstep(.56,.86,coarse.y+.18*lobes.y)*sky.strata.w*.35;
    mass=max(mass,veil);
    let erosion=select(.58,.15,mode==2);
    mass+=ragged*erosion*smoothstep(.02,.21,mass);
    if fine && mass>.02 {
        let grit=grain(vec3(q*4.,h*5.1)+vec3(.31,.17,.58));
        mass+=((grit.x-.5)*.24+(grit.y-.5)*.15)*select(1.,.42,mode==2);
        mass*=mix(.67,1.15,smoothstep(.22,.73,puffs.y));
    }
    return smoothstep(.055,.61,mass)*(1.-smoothstep(.92,1.,h));
}

fn drifting(p:vec3<f32>,i:u32)->vec2<f32> {return grain(p*sky.drift[i].w+sky.drift[i].xyz)-vec2(.466,.5);}
// Moist air rises in cells, wherever a region has enough of it, and turns to
// cloud at one height. The more there is, the higher the heap grows.
fn heap(p:vec3<f32>,h:f32)->f32 {
    let cloud=sky.conditions.x;
    let front=smoothstep(.55,.95,cloud);
    let region=drifting(vec3(p.x,0.,p.z),0u);
    let cell=drifting(p*vec3(1.,.45,1.),1u);
    let billow=drifting(p,2u);
    let supply=cloud-.44+1.15*region.y+.35*region.x+.85*cell.x+.30*cell.y;
    return supply+(.42+.5*h)*billow.x-mix(1.15,.55,front)*h;
}
fn density(p:vec3<f32>,h:f32,fine:bool)->f32 {
    if sky.art.x>.5 {return authored_density(p,h,fine);}
    if h<=0. || h>=1. {return 0.;}
    var mass=heap(p,h);
    if mass<-.16 {return 0.;}
    var low=h-.05;
    if fine {
        // Rain clouds sag, and hang down in rags.
        let front=smoothstep(.6,.95,sky.conditions.x);
        let sag=drifting(p,2u);
        low+=front*(.95*sag.y+.4*sag.x);
        let curl=drifting(p,3u);
        let fray=drifting(p+40.*vec3(curl,curl.x),4u);
        mass+=.36*curl.x+.20*fray.x;
        low+=(.06+.28*front)*curl.y+(.03+.16*front)*fray.x;
    }
    // Preserve a soft, eroded condensation boundary in the photographic
    // sky. Existing advected curl and fray define its detail; no extra noise
    // lookups are needed and the opaque core keeps its silhouette.
    let cinematic=sky.volume.w>.5;
    return smoothstep(select(0.,-.025,cinematic),select(.11,.17,cinematic),mass)
        *smoothstep(select(-.02,-.035,cinematic),select(.035,.052,cinematic),low);
}
// Ice far above, drawn out into fibres. `lean` is where the wind blows there.
fn fibres(at:vec2<f32>,lean:f32,slice:f32)->f32 {
    let region=grain(vec3(at.yx,slice))-.5;
    let bend=grain(vec3(at,slice+.46))-.5;
    let curl=grain(vec3(3.*at,slice+.21))-.5;
    // Whole numbers of cycles, as the place in them is wrapped: `lean` is a
    // multiple of a fifth, and these are multiples of five.
    let across=at.y+lean*at.x+.045*bend.y+.009*curl.y;
    let streak=grain(vec3(at.x,5.*across,slice+.12))-.5;
    let fibre=grain(vec3(2.*at.x,15.*across,slice+.33))-.5;
    let hair=grain(vec3(4.*at.x,35.*across,slice+.71))-.5;
    let much=smoothstep(.04,.55,region.y+.5*region.x+.4*curl.x);
    let thread=smoothstep(-.25,.70,.70*streak.x+.60*fibre.x+.40*hair.x+.45*bend.x);
    return much*mix(.16*much,1.,thread);
}
// Two heights of it, each with a wind of its own.
fn cirrus(ray:vec3<f32>)->f32 {
    let above=2600.-sky.observer.x;
    if above<=0. {return 0.;}
    let p=ray*range(ray.y,above);
    let at=p.xz*sky.drift[5].w+sky.drift[5].xz;
    let clear=(1.-fibres(at,.4,.31))*(1.-.7*fibres(at+.37,-.2,.83));
    return (1.-clear)*smoothstep(.02,.2,ray.y)*.75;
}

// Low, world-anchored shelf, turbulent updrafts and shower curtains.
// The surface field uses the same along/across rain footprint as ecology.
fn storm_cell(p:vec2<f32>)->vec2<f32>{
    let rel=p-sky.front.xy;
    var axes=vec2(dot(rel,sky.heading.xy),dot(rel,vec2(-sky.heading.y,sky.heading.x)));
    if sky.observer.w>.5 {
        // The same intervals as the shared native live weather lattice.
        let spans=vec2(192.*3.6,4.*6.28318530718/.107);
        axes-=spans*floor(axes/spans+vec2(.5));
    }
    return vec2(axes.x/max(1.,sky.front.z),axes.y);
}
fn storm_rain(cell:vec2<f32>)->f32{
    return sky.heading.z*(1.-smoothstep(.16,1.,abs(cell.x)))*(.62+.38*cos(abs(cell.y)*.107+cell.x*1.6));
}
fn storm_density(p:vec3<f32>,fine:bool)->f32{
    let cell=storm_cell(p.xz);
    let base=clamp(sky.heading.w,48.,120.);
    let height=p.y+sky.observer.x;
    let h=(height-base)/225.;
    // The leading roll projects over the rain. The upper anvil leans along
    // the travel direction, while individual feeder cells stay distinct.
    let across=cell.x-.26*max(h,0.);
    let width=1.05+.8*smoothstep(.22,.84,h);
    let margin=1.-smoothstep(width*.66,width*1.3,abs(across));
    if margin<=.001 || h>1.11 {return 0.;}
    var adv=vec3(cell.y,height,across*sky.front.z)+vec3(0.,sky.observer.y,0.);
    if sky.observer.w>.5 {
        // Keep texture detail continuous when the selected lane changes.
        let along=dot(p.xz,vec2(-sky.heading.y,sky.heading.x))+sky.aloft.z;
        let forward=dot(p.xz,sky.heading.xy)+sky.aloft.w-.26*max(h,0.)*sky.front.z;
        adv=vec3(along,height+sky.observer.y,forward);
    }
    if h<-.025 {
        // Smooth, broken curtains: correlate the visible showers with the
        // resolved precipitation footprint and advect fine streaks aloft.
        let rain=storm_rain(cell);
        var thread_coord=vec3(cell.y*.039,across*1.8,height*.008);
        if sky.observer.w>.5 {
            thread_coord=vec3(adv.x/15.,adv.z/62.,height*.008);
        }
        let thread=grain(thread_coord).y;
        return rain*(.04+.12*smoothstep(.22,.77,thread))*smoothstep(1.,18.,height)*(1.-smoothstep(-.15,-.015,h));
    }
    var q=adv;
    if sky.vortex.w>.001 {
        let rel=p.xz-sky.vortex.xy;
        let k=1.-smoothstep(.12,1.,length(rel)/max(1.,sky.vortex.z));
        let a=k*k*sky.vortex.w*(1.8-.2*sin(sky.observer.z));
        let turn=vec2(rel.x*cos(a)-rel.y*sin(a),rel.x*sin(a)+rel.y*cos(a))-rel;
        q+=vec3(turn.x,0.,turn.y);
    }
    let lift=grain(q/168.+vec3(.13,.37,.73));
    let billow=grain(q/62.+vec3(.04,.52,.31));
    let feeder=smoothstep(.27,.72,lift.y+.28*(lift.x-.45));
    let roll=exp(-square((h-.14-.08*(billow.y-.5))/.24));
    let tower=smoothstep(-.06,.18,h)*(1.-smoothstep(.29+.42*feeder,.58+.45*feeder,h));
    let cap=exp(-square((h-.76)/.11))*smoothstep(.24,.68,lift.y);
    let edge=.50*billow.x+.29*billow.y+.21*lift.x;
    var mass=max(roll*.72,tower*feeder*.98+cap*.42)*margin;
    mass+=(edge-.50)*.63;
    if fine {
        let detail=grain(q/15.+vec3(.72,.15,.31));
        mass+=(detail.x-.5)*.17+(detail.y-.5)*.095;
    }
    let lift_base=smoothstep(-.045,.055,h+.065*(billow.x-.5));
    return smoothstep(.07,.58,mass)*lift_base*sky.front.w;
}

// Intersection with the layer above 307 m (478 m deep by default). Stable form for shallow rays.
fn range(c:f32,height:f32)->f32{
    let b=c*42000.;
    let k=height*(84000.+height);
    return k/(sqrt(b*b+k)+b);
}
fn altitude(t:f32,c:f32)->f32{
    let h=t*(t+84000.*c);
    return (h/(sqrt(1764000000.+h)+42000.)+sky.observer.x-307.)*sky.volume.z;
}
// Where a ray is after so many metres, with the bend of the earth.
fn front_place(ray:vec3<f32>,t:f32)->vec3<f32>{
    let curved=t*(t+84000.*ray.y);
    return vec3(ray.x*t,curved/(sqrt(1764000000.+curved)+42000.),ray.z*t);
}
fn trace(ray:vec3<f32>,offset:f32)->vec4<f32>{
    let cloud=sky.conditions.x;
    let observer_height=sky.observer.x;
    let start=range(ray.y,max(1.,307.-observer_height));
    // Grazing rays travel much farther through the layer. Stratify in
    // distance and keep each ray's offset fixed across complete sweeps.
    let span=range(ray.y,max(2.,307.+sky.volume.y-observer_height))-start;
    let steps=i32(select(clamp(24.+.009*span,28.,52.),clamp(39.+.009*span,40.,68.),sky.art.x>.5));
    let delta=span/f32(steps);
    let cinematic=sky.volume.w>.5;
    let sun=normalize(vec3(sky.sun.x,max(select(.16,.035,cinematic),sky.sun.y),sky.sun.z));
    let sigma=select(.045,.034*sky.volume.x,sky.art.x>.5)*(1.+.21*smoothstep(.43,.93,cloud));
    var trans=1.;
    var brightness=.0;
    var height=.0;
    var rim=.0;
    if sky.front.w>.002 {
        let low=range(ray.y,max(1.,8.-observer_height));
        let high=range(ray.y,max(2.,clamp(sky.heading.w,48.,120.)+247.-observer_height));
        let n=i32(clamp(24.+(high-low)*.008,28.,44.));
        let step_size=(high-low)/f32(n);
        // Closer together only where there is some of it, as below.
        let part=step_size/3.;
        var ahead=storm_density(front_place(ray,low),false);
        for(var j=0;j<n && trans>.018;j++){
            let middle=low+(f32(j)+.5)*step_size;
            var most=max(ahead,storm_density(front_place(ray,middle),false));
            ahead=storm_density(front_place(ray,middle+.5*step_size),false);
            most=max(most,ahead);
            if most<.0005 {continue;}
            for(var i=0;i<3 && trans>.018;i++){
                let p=front_place(ray,low+f32(j)*step_size+(f32(i)+offset)*part);
                let rho=storm_density(p,true);
                if rho<.002 {continue;}
                let attenuation=1.-exp(-rho*part*.062);
                let local=storm_density(p+sun*28.,false);
                let far=storm_density(p+sun*78.,false);
                let light=exp(-2.4*local-1.9*far);
                let weight=trans*attenuation;
                let relative_h=smoothstep(30.,295.,p.y+observer_height);
                brightness+=weight*light;
                height+=weight*relative_h;
                rim+=weight*(1.-rho)*light;
                trans*=1.-attenuation;
            }
        }
    }
    let fine=delta/3.;
    let flat=sky.art.x<.5;
    for(var k=0;k<steps && trans>.018;k++) {
        // Most of the sky is empty. Look closer only where it may not be.
        let near=start+(f32(k)+.5)*delta;
        if flat && heap(ray*near,altitude(near,ray.y))<-.30 {continue;}
        for(var j=0;j<3 && trans>.018;j++) {
            let t=start+f32(k)*delta+(f32(j)+offset)*fine;
            let h=altitude(t,ray.y);
            let p=ray*t;
            let rho=density(p,h,true);
            if rho<=.002 {continue;}
            let absorb=1.-exp(-rho*fine*sigma);
            var deep=0.;
            var reach=14.;
            for(var i=0;i<4;i++) {
                deep+=density(p+sun*reach,h+sun.y*reach*sky.volume.z,false)*reach;
                reach*=2.1;
            }
            // Light that has scattered many times goes deeper than the first.
            let tau=deep*sigma*sky.volume.x;
            let light=.62*exp(-tau)+.27*exp(-.32*tau)+.11*exp(-.08*tau);
            let weight=trans*absorb;
            brightness+=weight*light;
            // The volume-weighted height distinguishes a shaded base from
            // sunlit lobes. The rim is transport through loose condensate.
            height+=weight*smoothstep(-.04,select(.36,.82,cinematic),h);
            if cinematic {rim+=weight*sqrt(max(0.,1.-rho))*exp(-.62*tau);}
            else {rim+=weight*(1.-rho)*exp(-tau);}
            trans*=1.-absorb;
        }
    }
    if flat {
        let ice=trans*cirrus(ray)*(1.-smoothstep(.5,.9,cloud));
        brightness+=ice*.75; height+=ice; rim+=ice*.35;
        trans-=ice;
    }
    let opacity=1.-trans;
    // The rays stop just short of black, and the sun would still shine through.
    return vec4(vec3(brightness,height,rim)/max(.00001,opacity),min(1.,opacity/.98));
}
@compute @workgroup_size(8,8,1)
fn main(@builtin(global_invocation_id) id:vec3<u32>){
    let x=id.x+u32(sky.output.x);
    let uv=(vec2<f32>(f32(x),f32(id.y))+.5)/sky.output.zw;
    let angle=(uv.x-.5)*6.283185307;
    let up=1.570796327*uv.y*uv.y;
    let y=sin(up);
    let l=cos(up);
    let ray=vec3(sin(angle)*l,y,-cos(angle)*l);
    let offset=fract(52.9829189*fract(dot(vec2<f32>(f32(x),f32(id.y)),vec2(.06711056,.00583715))));
    var bits=x*1664525u+id.y*1013904223u+0x9e3779b9u;
    bits=(bits^(bits>>16u))*0x7feb352du;
    bits=(bits^(bits>>15u))*0x846ca68bu;
    let jitter=f32((bits^(bits>>16u))>>8u)/16777216.;
    panorama[u32(sky.output.y)+id.y*u32(sky.output.z)+x]=pack4x8unorm(trace(ray,select(.35+.3*offset,.14+.72*jitter,sky.art.x>.5)));
}
