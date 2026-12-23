// Convective density and the curved atmospheric shell follow the shared
// AllWeatherJS port in distributed_game_world::weather::clouds (MIT).
struct SkyFrame {
    conditions:vec4<f32>, // cover, rain, snow, storm
    drift:vec4<f32>,
    sun:vec4<f32>,
    output:vec4<f32>,
}
@group(0) @binding(0) var<uniform> sky:SkyFrame;
@group(0) @binding(1) var<storage,read_write> panorama:array<u32>;
@group(1) @binding(0) var grain_map:texture_2d<f32>;
@group(1) @binding(1) var grain_sampler:sampler;
@group(1) @binding(2) var clime_map:texture_2d<f32>;
@group(1) @binding(3) var clime_sampler:sampler;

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

fn density(p:vec3<f32>,h:f32,fine:bool)->f32{
    if h<=0. || h>=1. {return 0.;}
    let cloud=sky.conditions.x;
    let front=smoothstep(.42,.95,cloud);
    let adv=p+sky.drift.xyz+vec3(-152.,-271.,44.);
    let column=adv-vec3(0.,438.8,0.)*h+vec3(-51.,6.,32.)*h*h;
    let uv=(column.xz+vec2(.48,-.41)*column.y)/52428.8+vec2(.247,.685);
    let clime=textureSampleLevel(clime_map,clime_sampler,uv,0.).rg;
    let weather=clime.r;
    let water=smoothstep(.348,.611,clime.g);
    let lift=grain(column/4480.+vec3(.23,.36,.83));
    let cell=grain(column.zxy*vec3(.000147,.000096,.000168)+vec3(.14,.81,.24));
    let convection=smoothstep(.29,.72,cell.y+.31*(cell.x-.43));
    let rising=(lift.y-.5)*.792+(weather-.5)*.779+.132*(lift.x-.46)+.358*(cell.y-.493)+.125*(cell.x-.473);
    let heat=1.-.55*sky.conditions.z;
    let head=heat*(.156+1.424*max(rising,.0)+.145*convection);
    let lift_h=h*h*(.6+.76*convection);
    var q=adv+vec3(-153.,12.,72.)*lift_h;
    q+=91.*vec3(lift.y-.45,.4*(lift.x-.53),.52-lift.y);
    q.y+=32.*(cell.y-.48);
    let billow=grain(q/1320.+vec3(.74,.132,.57));
    let belly=(1.-.72*front)*(.13*(billow.x-.47)+.042*(billow.y-.48));
    var base=h-.109+belly+.135*(lift.x-.45)+(.115+.14*front)*(billow.y-.5)
        +.077*(billow.x-.468)+.092*(weather-.48)+.089*(convection-.45);
    let shelf=1.-smoothstep(-.058,.113,base);
    let tower=(.31-.094*heat-.187*convection)*h*h+(.357-.114*convection)*h*h*h;
    var mass=rising+(billow.x-.46)*(.261+.451*h)+.192*(billow.y-.5)
        -.151-tower+head*h*.37-(.30-.12*front)*shelf;
    let shoulder=smoothstep(.023,.24,h)*(1.-smoothstep(.247,.599,h));
    mass+=shoulder*(.024+.077*(billow.x-.49))*(1.-front);
    mass+=.433*(cloud-.32)+(.022+.071*front)*(water-.5);
    mass+=clamp(2.44*h-.51,.0,1.)*(.178*(convection-.46)+.107*(lift.y-.41)+.082*(billow.y-.5));
    mass-=(1.-smoothstep(.318,.587,cloud))*(.058+.061*smoothstep(.04,.79,sky.sun.w));
    let stratus=.097-.57*abs(h-.27)+.28*(billow.x-.465)+.31*(weather-.5)+.25*(lift.y-.5)+front*(water-.5)*.136;
    mass=max(mass,stratus-.296*(1.-front))-.98*(1.-smoothstep(0.,.31,cloud));
    if sky.conditions.w>.01 {
        // Upturned leading roll and anvil beneath the storm shelf.
        let curl=.25*(billow.y-.47)+.15*(lift.y-.43)+.11*(weather-.47);
        let roll=.196-3.25*(h-.26)*(h-.26)+curl;
        let cap=.13-.84*abs(h-.794)+.58*curl;
        mass=mix(mass,max(mass,max(roll,cap)),sky.conditions.w);
        base+=sky.conditions.w*(-.072+.66*(billow.x-.495)+.4*(billow.y-.46)+.34*(lift.x-.48));
    }
    if mass<-.17{return 0.;}
    if fine {
        let fold=q+(billow.y-.45)*92.*vec3(1.,-.7,.45);
        let grit=grain((fold.yzx+sky.drift.yzx*.09)/345.+vec3(.26,.205,.05));
        let fray=grain((fold.zxy+sky.drift.zxy*.19+28.*(grit.y-.48))/94.+vec3(.03,.61,.205));
        let erosion=(grit.x-.49)*.202+.095*(grit.y-.5);
        let shred=fray.x-.503+.64*(fray.y-.5);
        let curls=(erosion*(.64+.79*h)+.09*shred)*(1.+.87*sky.conditions.w*(1.-smoothstep(.15,.43,h)));
        mass+=1.01*curls;
        base+=.49*curls;
        if mass<.115||base<.078 {
            let fringe=grain((fold+sky.drift.xyz*.092+9.*shred)/34.);
            let edge=(fringe.x-.48)*.061+(fringe.y-.53)*.028;
            mass+=edge*.53;
            base+=.485*edge;
        }
    }
    return smoothstep(-.02,.177,mass)*smoothstep(-.033,.088,base)*(1.-smoothstep(.9,1.,h));
}

// Intersection with a 307–785 m layer. Stable form for shallow rays.
fn range(c:f32,height:f32)->f32{
    let b=c*42000.;
    let k=height*(84000.+height);
    return k/(sqrt(b*b+k)+b);
}
fn altitude(t:f32,c:f32)->f32{
    let h=t*(t+84000.*c);
    return (h/(sqrt(1764000000.+h)+42000.)-307.)/478.;
}
fn trace(ray:vec3<f32>,offset:f32)->vec4<f32>{
    let cloud=sky.conditions.x;
    if cloud<.09 {return vec4(0.);}
    let start=range(ray.y,307.);
    // Grazing rays travel much farther through the layer. Stratify in
    // distance and keep each ray's offset fixed across complete sweeps.
    let span=range(ray.y,785.)-start;
    let steps=i32(clamp(24.+.009*span,28.,52.));
    let delta=span/f32(steps);
    let sun=normalize(vec3(sky.sun.x,max(.16,sky.sun.y),sky.sun.z));
    let sigma=.045*(1.+.21*smoothstep(.43,.93,cloud));
    var trans=1.;
    var brightness=.0;
    var height=.0;
    var rim=.0;
    for(var k=0;k<steps;k++){
        let t=start+(f32(k)+offset)*delta;
        let h=altitude(t,ray.y);
        let p=ray*t;
        let rho=density(p,h,true);
        if rho<=.002{continue;}
        let absorb=1.-exp(-rho*delta*sigma);
        // Low-frequency extinction toward the sun plus local silver lining.
        let local=density(p+sun*39.,h+sun.y*.0816,false);
        let far=density(p+sun*123.,h+sun.y*.257,false);
        let light=exp(-1.68*local-1.31*far);
        let weight=trans*absorb;
        brightness+=weight*(.075+.79*light+.23*(1.-rho)+.28*h);
        height+=weight*h;
        rim+=weight*(1.-rho)*light;
        trans*=1.-absorb;
        if trans<.018{break;}
    }
    let opacity=1.-trans;
    return vec4(vec3(brightness,height,rim)/max(.00001,opacity),opacity);
}
@compute @workgroup_size(8,8,1)
fn main(@builtin(global_invocation_id) id:vec3<u32>){
    let x=id.x+u32(sky.output.x);
    let uv=(vec2<f32>(f32(x),f32(id.y))+.5)/sky.output.zw;
    let angle=(uv.x-.5)*6.283185307;
    let y=uv.y*uv.y;
    let l=sqrt(max(.0,1.-y*y));
    let ray=vec3(sin(angle)*l,y,-cos(angle)*l);
    let offset=fract(52.9829189*fract(dot(vec2<f32>(f32(x),f32(id.y)),vec2(.06711056,.00583715))));
    panorama[u32(sky.output.y)+id.y*u32(sky.output.z)+x]=pack4x8unorm(trace(ray,.04+.92*offset));
}
