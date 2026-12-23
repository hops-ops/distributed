// Four independently phased spectral cascades and the room shore history.
struct SeaCell { displacement: vec4<f32>, shading: vec4<f32> };
@group(1) @binding(2) var<storage,read> spectrum_grid: array<SeaCell>;
@group(1) @binding(3) var<storage,read> contact_grid: array<vec4<f32>>;
@group(1) @binding(4) var<storage,read> cloud_pages:array<u32>;
const SEA_TAU: f32 = 6.28318530718;
const SEA_PERIODS = array<f32,4>(80.0,20.0,5.0,1.25);
fn sea_cell(band:u32, i:vec2<i32>)->SeaCell {
    let p=((i%32)+32)%32;
    return spectrum_grid[band*1024u+u32(p.x+p.y*32)];
}
fn sea_mix(a:SeaCell,b:SeaCell,t:f32)->SeaCell {
    return SeaCell(mix(a.displacement,b.displacement,t),mix(a.shading,b.shading,t));
}
fn sea_band(p:vec2<f32>,band:u32)->SeaCell {
    let pos=p*32.0/SEA_PERIODS[band];
    let i=vec2<i32>(floor(pos));let f=fract(pos);
    return sea_mix(sea_mix(sea_cell(band,i),sea_cell(band,i+vec2(1,0)),f.x),
                   sea_mix(sea_cell(band,i+vec2(0,1)),sea_cell(band,i+vec2(1,1)),f.x),f.y);
}
fn sea_delta(p:vec2<f32>,q:vec2<f32>)->vec2<f32> {
    let d=p-q;return d-1280.0*round(d/1280.0);
}
fn sea_runup(p:vec2<f32>,flow:f32)->f32 {
    let t=contact_grid[0].x;
    let q=p*SEA_TAU/1280.0;
    let group=0.58+0.42*cos(dot(q,vec2(35.,21.))-t*0.68);
    return 0.016*sin(t*0.19+dot(q,vec2(4.,3.)))+climate.field.z*0.021+
        sin(dot(q,vec2(134.,80.))-t*2.12)*group*(0.038+0.044*contact_grid[0].z)*(1.0-flow*0.41);
}
// Height, slope-x/z and suspended sediment from a bounded contact history.
fn sea_contacts(p:vec2<f32>)->vec4<f32> {
    var result=vec4(0.0);
    for(var i=0u;i<16u;i++) {
        let e=contact_grid[1u+i*2u];let data=contact_grid[2u+i*2u];
        let age=contact_grid[0].x-e.z;
        if age<0.0||age>=3.2||e.w<=0.0 {continue;}
        let d=sea_delta(p,e.xy);
        // Elliptical metric from water::interaction::ripple. The gradient
        // uses the same metric so the reflected highlights move with the crest.
        let packet=d-data.xy*(.043*age/(age+.18));
        let axis=packet-data.xy*(.29*dot(packet,data.xy)/(8.+dot(data.xy,data.xy)));
        let dist=sqrt(max(0.,dot(packet,axis)));
        let r=dist-age*2.5;
        let envelope=e.w*0.031*exp(-age*1.98-r*r*3.0);
        result.x+=envelope*cos(r*12.0);
        result=vec4(result.x,result.yz+(axis/max(.0001,dist))*(-envelope*(12.0*sin(r*12.0)+6.0*r*cos(r*12.0))),result.w);
        let drift=d-age*vec2(0.07,0.025)-data.xy*(0.16*age/(age+0.17));
        let along=dot(drift,data.xy);
        let d2=dot(drift,drift)-along*along/(5.6+dot(data.xy,data.xy));
        let suspended=smoothstep(0.,0.12,age)*(1.0-smoothstep(2.15,3.1,age))/(1.0+1.5*age);
        result.w+=data.w*e.w*suspended*exp(-d2/(data.z*data.z+0.044*age+0.0001));
    }
    return result;
}
// Use a common origin for the whole connected surface. Keep the phase
// continuous across the 32-room cut until each periodic lookup wraps it.
fn sea_phase(position: vec3<f32>) -> vec2<f32> {
    return u.custom[0].xy + position.xz / u.custom[0].z;
}
fn deform(position: vec3<f32>, normal: vec3<f32>, weather: vec2<f32>) -> vec3<f32> {
    let depth=position.y;
    let uv=sea_phase(position);
    let p=uv*40.0;
    let a=sea_band(p,0u).displacement;
    let b=sea_band(p,1u).displacement;
    let c=sea_band(p,2u).displacement;
    let history=shore_sample(uv);
    let ice=history.w;
    let shoal=smoothstep(0.0,0.24,depth)*(1.0-ice*0.95);
    let horizontal=shoal*0.58*(a.yz+b.yz+c.yz*0.4);
    let crest=(a.x+b.x+0.4*c.x)*shoal+sea_contacts(p).x*(1.0-ice);
    let swash=sea_runup(p,0.0)*(1.0-smoothstep(0.04,0.23,depth));
    let raised_depth=select(depth+crest+swash,history.z,history.z>0.001 && depth+crest+swash<history.z);
    // The mesh is always at the free surface. Only advancing swash
    // or retained water may climb onto a bank above that elevation.
    let displacement=max(crest+swash,raised_depth-depth);

    return vec3(position.x+horizontal.x,climate.ground.w+displacement*(1.0-ice*0.8),position.z+horizontal.y);
}

// Periodic value noise, so both the near-field detail and the sky remain
// coherent across the phase lattice and floating-origin rebases.
fn sea_hash(p:vec2<i32>)->f32 {
    let v=vec2<u32>(((p%4096)+4096)%4096);
    var h=v.x*1664525u+v.y*1013904223u+0x9e3779b9u;
    h=(h^(h>>16u))*0x7feb352du;h=(h^(h>>15u))*0x846ca68bu;
    return f32(h>>8u)/16777216.0;
}
fn sea_noise(p:vec2<f32>)->f32 {
    let i=vec2<i32>(floor(p));let f=fract(p);let t=f*f*(3.0-2.0*f);
    return mix(mix(sea_hash(i),sea_hash(i+vec2(1,0)),t.x),mix(sea_hash(i+vec2(0,1)),sea_hash(i+vec2(1,1)),t.x),t.y);
}
fn sea_fresnel(cosine:f32)->f32 {
    let c=clamp(abs(cosine),0.0,1.0);let eta=1.0/1.333;
    let t=sqrt(max(0.,1.0-eta*eta*(1.0-c*c)));
    let rs=(c-1.333*t)/(c+1.333*t);let rp=(1.333*c-t)/(1.333*c+t);
    return 0.5*(rs*rs+rp*rp);
}
fn sea_sky(ray:vec3<f32>,sun:vec3<f32>,moon:vec3<f32>,daylight:f32,night:f32)->vec3<f32> {
    let up=max(0.,ray.y);
    let horizon=climate.haze.rgb;
    let deep_sky=mix(vec3(0.018,0.027,0.075),vec3(0.055,0.24,0.52),daylight);
    let air=mix(horizon*1.38,deep_sky,smoothstep(0.0,0.72,up));
    let sd=max(dot(ray,sun),0.0);
    var color=cloudy(ray,air);
    color+=climate.solar.rgb*(pow(sd,22.)*0.14+pow(sd,240.)*1.2)*(0.35+0.65*daylight);
    color+=vec3(0.36,0.49,0.88)*pow(max(dot(ray,moon),0.0),1400.)*night*1.2;
    return ranges(ray,color);
}
fn sea_caustic(p:vec2<f32>,t:f32)->f32 {
    // The two travelling wave trains refract into narrow converging folds.
    let q=p*SEA_TAU/40.;
    let warp=0.32*vec2(sin(dot(q,vec2(3.,5.))+0.62*t),sin(dot(q,vec2(4.,-2.))-0.75*t));
    let a=sin(dot(q+warp,vec2(21.,13.))+0.85*t);
    let b=sin(dot(q+warp,vec2(-11.,26.))-0.67*t);
    let c=sin(dot(q+warp,vec2(11.,-17.))+0.37*t);
    return pow(1.0-smoothstep(0.015,0.31,min(abs(a+0.64*b+0.28*c),abs(b+0.55*c-0.23*a))),1.8);
}
// One random impact per local epoch with a long quiet interval. Wavelets
// contribute signed slopes to the reflections instead of luminous outlines.
fn sea_rain(p:vec2<f32>,t:f32,rain:f32)->vec3<f32> {
    let cell=vec2<i32>(floor(p));
    var ripple=vec3(0.);
    for(var z=-1;z<=1;z++) {for(var x=-1;x<=1;x++) {
        let i=cell+vec2(x,z);
        let cycle=t*.96+sea_hash(i);
        let age=fract(cycle);
        if age>.63 {continue;}
        let key=i+i32(floor(cycle))*vec2(101,991);
        let h=sea_hash(key+vec2(48,82));
        if h>rain {continue;}
        let d=p-vec2<f32>(i)-vec2(sea_hash(key+vec2(991,241)),sea_hash(key+vec2(701,957)));
        let radius=length(d);
        let gap=radius-(.032+age*(.78+.48*h));
        let strength=smoothstep(0.,.06,age)*(1.-smoothstep(.06,.63,age))*(.7+.44*h);
        let train=exp(-98.*gap*gap)*strength;
        let gradient=d/max(.001,radius)*sin(gap*41.)*train;
        ripple+=vec3(gradient,exp(-gap*gap*790.)*strength);
    }}
    return ripple;
}
// The gap between the two nearest Voronoi seeds is a frost crack or a
// bubble membrane. Jittered cells break the straight computational lattice.
fn sea_cells(p:vec2<f32>)->f32 {
    let i=vec2<i32>(floor(p));var first=10.;var second=10.;
    for(var z=-1;z<=1;z++){for(var x=-1;x<=1;x++){
        let j=i+vec2(x,z);
        let centre=vec2<f32>(j)+vec2(sea_hash(j),sea_hash(j+vec2(123,47)))*0.83+0.085;
        let d=length(p-centre);
        if d<first {second=first;first=d;} else {second=min(second,d);}
    }}
    return second-first;
}
fn shade(surface: VertexOut, base: vec4<f32>) -> vec4<f32> {
    let p=surface.uv*40.;let t=contact_grid[0].x;
    let signed_depth=surface.color.r;let sea=surface.color.g;let flow=surface.color.b;
    let history=shore_sample(surface.uv);
    let ice=clamp(history.w,0.,1.);let rain=clamp(climate.field.z,0.,1.);
    let wind=clamp(climate.field.y,0.,1.);let daylight=clamp(climate.field.w,0.,1.);
    let eye=normalize(u.camera.xyz-surface.position);
    let distance=length(surface.view_position);
    let detail=1.0-smoothstep(9.0,34.0,distance);
    let a=sea_band(p,0u);let b=sea_band(p,1u);let c=sea_band(p,2u);let d=sea_band(p,3u);
    let contact=sea_contacts(p);
    let liquid=1.0-ice;
    let swash=sea_runup(p,flow)*(1.0-smoothstep(0.04,0.23,signed_depth));
    let wave_height=(a.displacement.x+b.displacement.x+0.40*c.displacement.x)*smoothstep(0.,0.24,signed_depth);
    let depth=max(signed_depth+(wave_height+swash+contact.x)*liquid,history.z-max(0.,-signed_depth));
    let wade=max(0.0,depth);
    let flowphase=p*SEA_TAU/40.;
    let stream=vec2(cos(dot(flowphase,vec2(11.,7.))-t*2.9),sin(dot(flowphase,vec2(-5.,17.))+t*2.3));
    let slope=(a.shading.xy+b.shading.xy+c.shading.xy*detail+d.shading.xy*detail*0.75)*liquid;
    let fine=vec2(sea_noise(p*6.4+t*0.10),sea_noise(p.yx*6.4-t*0.09))-0.5;
    var ripples=vec3(0.);
    if rain>0.025 && detail>.05 {ripples=sea_rain(p*3.2,t,rain)*detail*liquid;}
    let normal_local=slope+ripples.xy*.146+contact.yz*liquid+stream*flow*0.036+fine*detail*(0.04+wind*0.10)*liquid;
    // Rooms are reflected about z when they enter the Y-up render world.
    let n=normalize(vec3(-normal_local.x,1.,normal_local.y));
    let sun=normalize(climate.sun.xyz);let moon=normalize(climate.moon.xyz);
    let f=sea_fresnel(dot(eye,n));
    let reflected=reflect(-eye,n);
    let refracted=refract(-eye,n,1.0/1.333);
    let path=wade/max(0.14,-refracted.y);
    let bed=water_bed(surface.view_position,refracted,path);
    let transmission=exp(-bed.w*vec3(3.48,1.49,1.08));
    let scatter=mix(vec3(0.021,0.46,0.50),vec3(0.01,0.21,0.36),sea*0.77);
    let lit=mix(.13,.92,daylight)*(1.-.26*climate.air.x);
    var body=bed.rgb*transmission+scatter*(1.-transmission)*lit;
    body+=vec3(.021,.065,.078)*smoothstep(.002,.27,bed.w)*daylight;
    // A soft, spreading silt plume dissipates into the current.
    let plume=contact.w*(0.5+0.6*sea_noise(p*6.4-t*0.12));
    body=mix(body,vec3(0.37,0.53,0.34)*lit,.36*(1.-exp(-plume)));
    let sun_ray=refract(-sun,n,1./1.333);
    let focus=sea_caustic(p+sun_ray.xz*wade/max(0.22,-sun_ray.y),t);
    let jacobian=a.shading.z*b.shading.z*c.shading.z;
    let concentration=clamp(1.0/max(0.22,jacobian),0.0,3.6);
    let caustic=(focus*0.44+0.14*(concentration-1.0))*exp(-wade*2.4)*smoothstep(0.,0.023,wade)*detail*liquid;
    body+=climate.solar.rgb*vec3(0.46,0.92,0.67)*max(0.,caustic)*daylight;
    let backdrop=sea_sky(reflected,sun,moon,daylight,climate.moon.w);
    let sky=water_reflection(surface.view_position,reflected,backdrop,detail*liquid);
    var color=mix(body,sky,.085+.915*f);
    // Physically motivated rough specular surface: spectral slopes carry
    // roughness into the far field as unresolved capillary waves fade out.
    let halfvector=normalize(eye+sun);
    let variance=c.shading.w+d.shading.w;
    let rough=clamp(0.065+sqrt(max(variance,0.))*0.18+(1.-detail)*0.11+rain*0.05,0.065,0.29);
    let nh=max(0.,dot(n,halfvector));let a2=rough*rough;
    let lobe=a2/(3.14159*pow(max(0.0001,nh*nh*(a2-1.)+1.),2.));
    let spec=clamp(lobe*f*dot(n,sun),0.,1.1)*(0.55+0.45*detail);
    color+=climate.solar.rgb*spec*daylight*liquid;
    let moon_half=normalize(eye+moon);
    color+=vec3(0.45,0.59,1.)*pow(max(0.,dot(n,moon_half)),120.)*climate.moon.w*0.32*liquid;
    // A fluctuating trail below each nearby lantern follows the wave
    // normals. Broaden the lobe at grazing angles to keep it continuous.
    for(var i=0u;i<light_count();i++){
        if light_type(i)!=1.0 {continue;}
        let delta=u.light_position[i].xyz-surface.position;
        let d2=dot(delta,delta);
        if d2>121.0 || delta.y<0.0 {continue;}
        let lamp=delta*inverseSqrt(max(d2,0.001));
        let h=normalize(eye+lamp);
        let facing=max(0.,dot(n,h));
        let rim=(1.-d2/121.)*(1.-d2/121.);
        let shine=pow(facing,mix(128.,33.,rough*2.9));
        let glow=pow(facing,13.)*.10+.039*max(0.,dot(n,lamp));
        color+=u.light_color[i].rgb*(.91*shine*liquid+glow)*rim/(1.+d2);
    }
    // Aerated wave crests plus the two independent foam stores. Coherent
    // lacelike cells and fine pores preserve actual history rather than
    // drawing a fixed white border along the generated coastline.
    let spectral_foam=clamp(a.displacement.w+b.displacement.w+c.displacement.w*0.7,0.,1.);
    let whorl=sea_noise(p*3.2+vec2(-t*0.22,t*0.13));
    let pore=sea_noise(p*25.6+whorl*4.1);
    let web=sea_cells(p*6.4+whorl*0.65);
    let lace=1.0-smoothstep(0.035,0.22,web);
    let front=wade-0.025+(whorl-0.5)*0.021;
    let bank=exp(-(front*front)/0.000196)*smoothstep(0.0,0.009,wade);
    let filament=(wade-0.055+(whorl-0.5)*0.028)/0.011;
    let strand=exp(-filament*filament)*0.25;
    let crest=smoothstep(0.68,0.98,1.0-jacobian)*sea;
    let foam_mass=clamp(spectral_foam*0.58+(history.y*0.65+0.48)*bank+strand*history.y+crest*0.22+abs(contact.x)*2.,0.,1.);
    let foam=foam_mass*mix(0.08+0.92*lace,0.63,foam_mass)*(0.7+0.3*pore)*liquid;
    color=mix(color,mix(vec3(0.45,0.58,0.57),vec3(0.90,0.97,0.94),pore)*mix(0.33,1.,daylight),foam);
    color+=vec3(.076,.139,.15)*ripples.z*lit;
    if ice>0.025 {
        let cracks=sea_cells(p*3.2+sea_noise(p*3.2)*0.4);
        let hairline=1.0-smoothstep(0.014,0.055,cracks);
        let snow=climate.ground.x*sea_noise(p*3.2);
        let frost_color=mix(vec3(0.20,0.40,0.48),vec3(0.73,0.86,0.89),snow+0.23);
        let frozen=mix(frost_color,vec3(0.92,0.99,1.),hairline*0.65)+sky*0.26;
        color=mix(color,frozen*mix(0.34,1.0,daylight),ice);
    }
    let film=smoothstep(0.,0.017,wade);
    return vec4(max(color,vec3(0.)),film*base.a);
}
