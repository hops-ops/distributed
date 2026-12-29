// Four independently phased spectral cascades and the room shore history.
// Header (time, active impacts, wind, hulls), pairs of impact vectors, then hull triples.
@group(1) @binding(3) var<storage,read> contact_grid: array<vec4<f32>>;
// Hull coordinates use the frame's floating origin. Spectral coordinates
// wrap every 32 rooms and would put the boat in the wrong place at a cut.
fn sea_hulls(point: vec2<f32>) -> HullContactSample {
    var hit = HullContactSample(0., vec2(0.), 0., 0.);
    let count = u32(contact_grid[0].w);
    if count == 0u { return hit; }
    let start = 1u + 2u * u32(contact_grid[0].y);
    for (var i = 0u; i < count; i++) {
        let base = start + 3u*i;
        let frame = contact_grid[base];
        let delta = point - frame.xy;
        // Largest supported skiff has a pressure footprint under 4 m.
        if dot(delta, delta) >= 16. { continue; }
        let h = hull_contact_sample(point, frame, contact_grid[base+1u], contact_grid[base+2u]);
        hit.height += h.height;
        hit.slope += h.slope;
        hit.foam = max(hit.foam, h.foam);
        hit.exclusion = max(hit.exclusion, h.exclusion);
    }
    // Adjacent hulls can pass through each other. Limit interference.
    hit.height = clamp(hit.height, -.12, .27);
    hit.slope = hit.slope / max(1., length(hit.slope) * .46);
    return hit;
}
fn sea_delta(p:vec2<f32>,q:vec2<f32>)->vec2<f32> {
    let d=p-q;return d-1280.0*round(d/1280.0);
}
fn sea_runup(p:vec2<f32>,flow:f32,rain:f32)->f32 {
    let t=contact_grid[0].x;
    let q=p*SEA_TAU/1280.0;
    let group=0.58+0.42*cos(dot(q,vec2(35.,21.))-t*0.68);
    return 0.016*sin(t*0.19+dot(q,vec2(4.,3.)))+rain*0.021+
        sin(dot(q,vec2(134.,80.))-t*2.12)*group*(0.038+0.044*contact_grid[0].z)*(1.0-flow*0.41);
}
// The ring that runs out from a contact: the way across its crest, how far from the crest
// this is, and how high it still is.
fn contact_ring(d:vec2<f32>,data:vec4<f32>,age:f32,strength:f32)->vec4<f32> {
    // Elliptical metric from water::interaction::ripple. The gradient
    // uses the same metric so the reflected highlights move with the crest.
    let packet=d-data.xy*(.043*age/(age+.18));
    let axis=packet-data.xy*(.29*dot(packet,data.xy)/(8.+dot(data.xy,data.xy)));
    let dist=sqrt(max(0.,dot(packet,axis)));
    let r=dist-age*2.5;
    return vec4(axis/max(.0001,dist),r,strength*0.031*exp(-age*1.98-r*r*3.0));
}
// Each crest is a lens that gathers the sun on the bed below, and the trough beside it
// goes without. How much light a place of the bed gets, 1 where the water is flat.
// As in Overclock.js, https://github.com/Cookiebubba/Overclock.js (MIT, Copyright (c) 2026
// The engine contributors).
fn contact_light(p:vec2<f32>,wade:f32,pixel:f32)->f32 {
    var bend=0.;
    for(var i=0u;i<u32(contact_grid[0].y);i++) {
        let e=contact_grid[1u+i*2u];
        let ring=contact_ring(sea_delta(p,e.xy),contact_grid[2u+i*2u],e.z,e.w);
        bend+=ring.w*144.*cos(ring.z*12.);
    }
    let area=1.-.25*min(wade,1.)*bend;
    let blur=.20+3.*pixel;
    let light=min(sqrt((1.+blur*blur)/(area*area+blur*blur)),3.);
    return mix(light,1.,smoothstep(.04,.16,pixel));
}
// Height, slope-x/z and suspended sediment from a bounded contact history.
// How much the same contacts stir the water, for the plankton in it.
var<private> sea_stirred:f32;
fn sea_contacts(p:vec2<f32>)->vec4<f32> {
    sea_stirred=0.;
    var result=vec4(0.0);
    let count = u32(contact_grid[0].y);
    for(var i=0u;i<count;i++) {
        let e=contact_grid[1u+i*2u];let data=contact_grid[2u+i*2u];
        let age=e.z;
        let d=sea_delta(p,e.xy);
        sea_stirred+=e.w*exp(-age*1.15)*(1.-smoothstep(2.3,3.2,age))*
            exp(-dot(d,d)/(.10+.75*age));
        let ring=contact_ring(d,data,age,e.w);
        let r=ring.z;
        result.x+=ring.w*cos(r*12.0);
        result=vec4(result.x,result.yz-ring.xy*ring.w*(12.0*sin(r*12.0)+6.0*r*cos(r*12.0)),result.w);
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
    let uv=sea_phase(position);
    let stage=water_stage(uv);
    let depth=position.y+stage.x;
    let p=uv*40.0;
    let a=sea_band(p,0u).displacement;
    let b=sea_band(p,1u).displacement;
    let c=sea_band(p,2u).displacement;
    let history=shore_sample(uv);
    let ice=history.w;
    let shoal=smoothstep(0.0,0.24,depth)*(1.0-ice*0.95);
    let horizontal=shoal*0.58*(a.yz+b.yz+c.yz*0.4);
    let world=(u.model*vec4(position.x+horizontal.x,0.,position.z+horizontal.y,1.)).xz;
    let hull=sea_hulls(world);
    let crest=(a.x+b.x+0.4*c.x+hull.height)*shoal+sea_contacts(p).x*(1.0-ice);
    let swash=sea_runup(p,weather.y,shore_rain(uv))*(1.0-smoothstep(0.04,0.23,depth))*(1.0-ice);
    let wave=(crest+swash)*(1.0-ice*0.8);
    let raised_depth=select(depth+wave,history.z,history.z>0.001 && depth+wave<history.z);
    // The mesh is always at the free surface. Only advancing swash
    // or retained water may climb onto a bank above that elevation.
    let displacement=raised_depth-depth;

    return vec3(position.x+horizontal.x,climate.ground.w+stage.x+displacement,position.z+horizontal.y);
}

// Periodic value noise, so both the near-field detail and the sky remain
// coherent across the phase lattice and floating-origin rebases.
fn sea_hash(p:vec2<i32>)->f32 {
    let v=vec2<u32>(p)&vec2(4095u);
    var h=v.x*1664525u+v.y*1013904223u+0x9e3779b9u;
    h=(h^(h>>16u))*0x7feb352du;h=(h^(h>>15u))*0x846ca68bu;
    return f32(h>>8u)/16777216.0;
}
fn sea_noise(p:vec2<f32>)->f32 {
    let i=vec2<i32>(floor(p));let f=fract(p);let t=f*f*(3.0-2.0*f);
    return mix(mix(sea_hash(i),sea_hash(i+vec2(1,0)),t.x),mix(sea_hash(i+vec2(0,1)),sea_hash(i+vec2(1,1)),t.x),t.y);
}

fn stretched_noise(position:vec2<f32>, axis:vec2<f32>)->f32 {
    let p=position*3.2;
    return .40*sea_noise(p)+.30*sea_noise(p+axis*1.8)+.30*sea_noise(p-axis*1.8);
}

// Two overlapping, short advection windows avoid the growing displacement
// and phase jumps of multiplying a changing current by the whole clock.
// Each window moves at the sampled physical velocity before it dissolves.
fn transported_noise(p:vec2<f32>, current:vec2<f32>, t:f32)->f32 {
    let a=fract(t/3.2);
    let b=fract(a+.5);
    let axis=current/max(.05,length(current));
    let n0=stretched_noise(p-current*(3.2*a),axis);
    let n1=stretched_noise(p-current*(3.2*b),axis);
    return mix(n0,n1,abs(2.*a-1.));
}
fn sea_fresnel(cosine:f32)->f32 {
    let c=clamp(abs(cosine),0.0,1.0);let eta=1.0/1.333;
    let t=sqrt(max(0.,1.0-eta*eta*(1.0-c*c)));
    let rs=(c-1.333*t)/(c+1.333*t);let rp=(1.333*c-t)/(1.333*c+t);
    return 0.5*(rs*rs+rp*rp);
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
// Plankton answers a disturbance with cold light: a soft cloud with bright
// grains in it that wink out one by one.
fn sea_plankton(p:vec2<f32>,stir:f32,t:f32)->vec3<f32> {
    let strength=climate.wonder.y*climate.moon.w*stir;
    if strength<.004 {return vec3(0.);}
    let cloud=.35+1.1*sea_noise(p*3.2+vec2(t*.21,-t*.17));
    let grain=sea_noise(p*38.4+vec2(t*.4,t*.3));
    let wink=smoothstep(.72,.93,grain)*(.5+.5*sin(t*3.+grain*90.));
    let light=strength*cloud;
    return vec3(.02,.62,.95)*(1.-exp(-2.6*light))+vec3(.45,1.,.92)*wink*min(1.,2.4*light);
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
// After it a random number of the cell. The cells repeat after `n`, a power of two.
fn sea_cells(p:vec2<f32>,n:i32)->vec2<f32> {
    let i=vec2<i32>(floor(p));var first=10.;var second=10.;var nearest=i;
    for(var z=-1;z<=1;z++){for(var x=-1;x<=1;x++){
        let j=i+vec2(x,z);
        let k=j&vec2(n-1);
        let centre=vec2<f32>(j)+vec2(sea_hash(k),sea_hash(k+vec2(123,47)))*0.83+0.085;
        let d=dot(p-centre,p-centre);
        second=min(second,max(first,d));
        if d<first {first=d;nearest=k;}
    }}
    return vec2(sqrt(second)-sqrt(first),sea_hash(nearest+vec2(71,19)));
}
// Where ice ends it is broken into floes, that lie farther apart and are fewer the less
// of the water it covers.
fn sea_floes(p:vec2<f32>,much:f32,pixel:f32)->f32 {
    if much<=0. || much>=1. {return much;}
    let floe=sea_cells(p*.8+.35*vec2(sea_noise(p*3.2),sea_noise(p*3.2+17.)),1024);
    let whole=smoothstep(0.,.05,much-mix(.06,.80,floe.y));
    let gap=.55*(1.-much)*(1.-much);
    return mix(whole*smoothstep(gap,gap+.03+pixel,floe.x),much,smoothstep(.15,.6,pixel));
}
// Water-to-air Fresnel power. The critical angle is evaluated with the
// inverse refractive index of the above-water branch; TIR retains all light.
fn sea_exit_transmission(cosine:f32)->f32 {
    let c=clamp(cosine,0.,1.);
    let eta=1.333;
    let sin2=eta*eta*(1.-c*c);
    if sin2>=1. {return 0.;}
    let t=sqrt(max(0.,1.-sin2));
    let rs=(eta*c-t)/max(.0001,eta*c+t);
    let rp=(c-eta*t)/max(.0001,c+eta*t);
    return 1.-.5*(rs*rs+rp*rp);
}
// A short reflected ray beneath the interface can hit the actual reef or
// nearby masonry in the retained scene. Unresolved rays retain the deeper
// water's color, while resolved ones lose red over their submerged path.
fn sea_under_reflection(v:vec3<f32>,ray:vec3<f32>,fallback:vec3<f32>,detail:f32)->vec3<f32>{
    if detail<.05 || ray.y>-.01 {return fallback;}
    let dir=(u.view*vec4(ray,0.)).xyz;
    var near=.025;var far=.11;
    for(var i=0;i<13;i++){
        let q=v+dir*far;
        if q.z>-.10 {break;}
        let uv=water_screen(q);
        if any(uv<vec2(0.)) || any(uv>vec2(1.)) {break;}
        let gap=-q.z-viewport_read_depth(uv);
        if gap>0. {
            if gap>.22+far*.35 {break;}
            for(var j=0;j<3;j++){
                let mid=(near+far)*.5;
                let point=v+dir*mid;
                if -point.z>viewport_read_depth(water_screen(point)){far=mid;}else{near=mid;}
            }
            let point=v+dir*far;
            let pos=water_screen(point);
            let miss=-point.z-viewport_read_depth(pos);
            let confidence=(1.-smoothstep(.05,.22+far*.025,abs(miss)))*water_edge(pos)*detail;
            let transmission=exp(-far*vec3(.53,.17,.11));
            let color=viewport_read_color(pos)*transmission+fallback*(1.-transmission);
            return mix(fallback,color,confidence*.72);
        }
        near=far;
        far=far*1.31+.071;
    }
    return fallback;
}
fn shade(surface: VertexOut, base: vec4<f32>) -> vec4<f32> {
    let c=sea_surface(surface, base);
    let there=ground_present(surface.position);
    if there>=1. || underground(surface.position)>.5 {return aired(c,surface);}
    let ray=surface.position-u.camera.xyz;
    return vec4(mix(country(ray,length(ray)),hazed(c.rgb,surface),there),c.a);
}
fn sea_surface(surface: VertexOut, base: vec4<f32>) -> vec4<f32> {
    let p=surface.uv*40.;let t=contact_grid[0].x;
    let pixel=max(length(dpdx(p)),length(dpdy(p)));
    // The high-water reserve, dry bank and boat cutouts all have zero
    // coverage. This transparent pass never writes depth.
    if surface.color.r<=-.38 {return vec4(0.);}
    let stage=water_stage(surface.uv);
    let signed_depth=surface.color.r+stage.x;let sea=surface.color.g;let flow=surface.color.b;
    let history=shore_sample(surface.uv);
    let cold=clamp(history.w,0.,1.);let ice=sea_floes(p,cold,pixel);let rain=clamp(shore_rain(surface.uv),0.,1.);
    let wind=clamp(climate.field.y,0.,1.);let daylight=clamp(climate.field.w,0.,1.);
    let eye=normalize(u.camera.xyz-surface.position);
    let distance=length(surface.view_position);
    let detail=1.0-smoothstep(9.0,34.0,distance);
    let a=sea_band(p,0u);let b=sea_band(p,1u);let c=sea_band(p,2u);let d=sea_band(p,3u);
    let contact=sea_contacts(p);
    let hull=sea_hulls(surface.position.xz);
    let liquid=1.0-ice;
    let swash=sea_runup(p,flow,rain)*(1.0-smoothstep(0.04,0.23,signed_depth));
    let wave_height=(a.displacement.x+b.displacement.x+0.40*c.displacement.x+hull.height)*smoothstep(0.,0.24,signed_depth);
    let wave=(wave_height*(1.-cold*.95)+(swash+contact.x)*(1.-cold))*(1.-cold*.8);
    let depth=select(signed_depth+wave,max(signed_depth+wave,history.z),history.z>0.001);
    let wade=max(0.0,depth);
    if wade==0. || hull.exclusion==1. {return vec4(0.);}
    // A displaced corner may move laterally across a steep bank. Use
    // the retained bed depth as a second optical shoreline so the sheet
    // feathers into the actual receiver, including the reserved high-water
    // contour, rather than drawing a hard intersecting triangle.
    let at=water_screen(surface.view_position);
    let below=(climate.edge.w>.001 || u.camera.y<surface.position.y-.003) && eye.y<.02;
    let receiver_depth=viewport_read_depth(at);
    let gap=receiver_depth+surface.view_position.z;
    let receiver=surface.view_position*(receiver_depth/max(.001,-surface.view_position.z));
    let bed_gap=dot(u.view[1].xyz,surface.view_position-receiver);
    let receiver_fade=smoothstep(0.,.036,max(bed_gap,gap*.025));
    if !below && receiver_fade==0. {return vec4(0.);}
    let clipped_edge=smoothstep(-.38,-.32,surface.color.r);
    let downhill=water_downhill(surface.uv,stage.yz);
    let current=water_current(surface.uv);
    let speed=length(current);
    let across=vec2(-current.y,current.x)/max(.05,speed);
    let motion=smoothstep(.015,.38,speed);
    // Motion weights every use of this pair of advected noise fields.
    var transport=0.;
    if motion>0. {transport=transported_noise(p,current,t);}
    let stream=across*(transport-.5)*motion*2.;
    let hull_gradient=hull.slope*vec2(1.,-1.)*smoothstep(0.,.24,signed_depth);
    let fresh=1.-smoothstep(.02,.30,sea);
    let waves=mix(a.shading.xy+b.shading.xy+c.shading.xy*detail+d.shading.xy*detail*.75,
        pond_slope(p,c.shading.xy,d.shading.xy,current,wade,pixel,t),fresh);
    let slope=(waves+hull_gradient)*liquid;
    var fine=vec2(0.);
    if detail>0. {fine=vec2(sea_noise(p*6.4+t*0.10),sea_noise(p.yx*6.4-t*0.09))-0.5;}
    var ripples=vec3(0.);
    if rain>0.025 && detail>.05 {
        if fresh<1. {ripples=sea_rain(p*3.2,t,rain)*.146*detail*liquid*(1.-fresh);}
        if fresh>0. {ripples+=vec3(pond_rain(p,rain,pixel,t)*liquid*fresh,0.);}
    }
    let normal_local=slope-downhill+ripples.xy+contact.yz*liquid+stream*flow*0.036+fine*detail*(0.04+wind*0.10)*liquid*(1.-fresh);
    // Rooms are reflected about z when they enter the Y-up render world.
    let n=normalize(vec3(-normal_local.x,1.,normal_local.y));
    let sun=normalize(climate.sun.xyz);let moon=normalize(climate.moon.xyz);
    if below {
        // Snell's window transmits the sky only inside the exit cone. A
        // three-sample roughness average softens its moving wave facets.
        let air_ray=refract(-eye,-n,1.333);
        let facing=max(0.,-dot(eye,n));
        let transmitted=.22*sea_exit_transmission(facing-.035)+.56*sea_exit_transmission(facing)+.22*sea_exit_transmission(facing+.035);
        var sky_ray=normalize(vec3(-eye.x,.035,-eye.z));
        if dot(air_ray,air_ray)>.00001 {sky_ray=normalize(air_ray);}
        let sky=sea_sky(sky_ray,sun,moon,daylight,climate.moon.w);
        // Read along the refracted outgoing direction and reject a sample
        // on a nearer submerged object, or one beyond the actual viewport.
        let air_view=(u.view*vec4(sky_ray,0.)).xyz;
        let outgoing=surface.view_position+air_view*min(5.,2.+distance*.23);
        var looking_out=sky;
        if outgoing.z<-.065 {
            let warped=water_screen(outgoing);
            let depth=viewport_read_depth(warped);
            let valid=water_edge(warped)*smoothstep(.018,.35,depth+surface.view_position.z);
            looking_out=mix(sky,viewport_read_color(warped),.69*valid*water_edge(at));
        }
        let shimmer=sea_noise(p*1.76+vec2(t*.12,-t*.09))*.19+.91;
        let green=from_rock(p);
        let haze=mix(mix(vec3(.028,.17,.24),vec3(.10,.38,.42),.24+.71*daylight),mix(vec3(.13,.14,.06),vec3(.07,.27,.24),green)*(.2+.8*daylight),fresh);
        let underside=haze*shimmer;
        let mirror_ray=reflect(-eye,-n);
        let mirrored=sea_under_reflection(surface.view_position,mirror_ray,underside,detail);
        let glint=pow(max(0.,dot(sky_ray,sun)),42.)*climate.solar.w;
        let caustic=sea_noise(p*4.3+vec2(t*.13,-t*.09));
        let glow=mix(vec3(.015,.095,.13),mix(vec3(.07,.07,.03),vec3(.03,.10,.09),green),fresh)*(.30+.70*caustic)*daylight;
        var underwater=mix(mirrored+glow,looking_out+climate.solar.rgb*glint*.14,transmitted);
        underwater+=sea_plankton(p,sea_stirred+hull.foam,t)*(1.-ice);
        let lit_ice=mix(underwater,vec3(.23,.42,.47)*(.32+.68*daylight),ice);
        return vec4(max(lit_ice,vec3(0.)),smoothstep(0.,.035,wade)*clipped_edge*base.a*(1.-hull.exclusion));
    }
    let f=sea_fresnel(dot(eye,n));
    let reflected=reflect(-eye,n);
    let refracted=refract(-eye,n,1.0/1.333);
    let path=wade/max(0.14,-refracted.y);
    let bed=water_bed(surface.view_position,refracted,path,at,gap);
    let lit=mix(.13,.92,daylight)*(1.-.26*climate.air.x);
    let direct=clamp(climate.solar.w,0.,1.)*below_clouds(surface.position);
    let backdrop=sea_sky(reflected,sun,moon,daylight,climate.moon.w);
    let sun_ray=refract(-sun,n,1./1.333);
    let focus=sea_caustic(p+sun_ray.xz*wade/max(0.22,-sun_ray.y),t)*(.7+.3*sea_noise(p*.8+vec2(t*.08,-t*.06)));
    // From where the eye sees the bed back up along the light to the surface.
    let entry=p+refracted.xz*path+sun_ray.xz*wade/min(-.22,sun_ray.y);
    let rings=1.+direct*(contact_light(entry,wade,pixel)-1.);
    let jacobian=a.shading.z*b.shading.z*c.shading.z;
    // A soft, spreading silt plume dissipates into the current.
    let plume=.36*(1.-exp(-contact.w*(0.5+0.6*sea_noise(p*6.4-t*0.12))));
    var color=vec3(0.); var sky=backdrop;
    if fresh<1. {
        let transmission=exp(-bed.w*vec3(3.48,1.49,1.08));
        let scatter=mix(vec3(0.021,0.46,0.50),vec3(0.01,0.21,0.36),sea*0.77);
        var body=bed.rgb*transmission*rings+scatter*(1.-transmission)*lit;
        body+=vec3(.021,.065,.078)*smoothstep(.002,.27,bed.w)*daylight;
        body=mix(body,vec3(0.37,0.53,0.34)*lit,plume);
        let concentration=clamp(1.0/max(0.22,jacobian),0.0,3.6);
        let caustic=(focus*0.44+0.14*(concentration-1.0))*exp(-wade*2.4)*smoothstep(0.,0.023,wade)*detail*liquid;
        // Tight caustic folds require directional sunlight. The diffuse sky
        // still lights the submerged bed, but an opaque storm canopy cannot
        // produce equally bright focused patterns.
        body+=climate.solar.rgb*vec3(0.46,0.92,0.67)*max(0.,caustic)*daylight*(.08+.92*direct);
        sky=water_reflection(surface.view_position,reflected,backdrop,detail*liquid);
        color=mix(body,sky,.085+.915*f);
    }
    if fresh>0. {
        // The light has come down through the water before the eye looks through it.
        let green=from_rock(p);
        let through=exp(-mix(PEAT,MELT,green)*(bed.w+wade));
        let glint=max(.5,1.+.9*direct*(focus-.25)*smoothstep(0.,.06,wade)*detail*(.35+.65*motion)
            +1.5*direct*brook_net(p+sun_ray.xz*wade,wade,speed,pixel,t));
        let silt=mix(mix(SILT,GLOW,green),vec3(.115,.078,.040),plume)*lit*lit;
        let body=linear(bed.rgb)*through*glint*rings+silt*(1.-through*(1.-plume));
        let mirrored=pond_mirror(surface.view_position,reflected,linear(backdrop));
        color=mix(color,shown(mix(body,mirrored,f)),fresh);
    }
    // Physically motivated rough specular surface: spectral slopes carry
    // roughness into the far field as unresolved capillary waves fade out.
    let halfvector=normalize(eye+sun);
    let variance=c.shading.w+d.shading.w;
    let rough=clamp(0.065+sqrt(max(variance,0.))*0.18+(1.-detail)*0.11+rain*0.05,0.065,0.29);
    let nh=max(0.,dot(n,halfvector));let a2=rough*rough;
    let lobe=a2/(3.14159*pow(max(0.0001,nh*nh*(a2-1.)+1.),2.));
    let spec=clamp(lobe*f*dot(n,sun),0.,1.1)*(0.55+0.45*detail);
    color+=climate.solar.rgb*spec*direct*liquid*(1.-fresh);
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
    let spectral_foam=clamp(a.displacement.w+b.displacement.w+c.displacement.w*0.7,0.,1.)*(1.-fresh);
    let whorl=mix(sea_noise(p*3.2),transport,motion);
    let pore=sea_noise(p*25.6+whorl*4.1);
    let front=wade-0.025+(whorl-0.5)*0.021;
    let bank=exp(-(front*front)/0.000196)*smoothstep(0.0,0.009,wade)*(1.-fresh);
    let filament=(wade-0.055+(whorl-0.5)*0.028)/0.011;
    let strand=exp(-filament*filament)*0.25;
    let crest=smoothstep(0.68,0.98,1.0-jacobian)*sea;
    let bow=hull.foam*(.86+.75*pore)*smoothstep(.025,.18,wade);
    let current_lace=smoothstep(.54,.76,transport)*motion*flow*(1.-.65*sea)*smoothstep(.025,.24,wade)*mix(1.,smoothstep(.9,1.6,speed),fresh);
    let foam_mass=clamp(spectral_foam*0.58+(history.y*0.65+0.48)*bank+strand*history.y*(1.-fresh)+crest*0.22+abs(contact.x)*2.+bow+current_lace*.66,0.,1.);
    var foam=0.;
    // The nine-cell search only contributes where foam is present.
    if foam_mass>0. && liquid>0. {
        let web=sea_cells(p*6.4+whorl*0.65,4096).x;
        let lace=1.0-smoothstep(0.035,0.22,web);
        foam=foam_mass*mix(0.08+0.92*lace,0.63,foam_mass)*(0.7+0.3*pore)*liquid;
        color=mix(color,mix(vec3(0.45,0.58,0.57),vec3(0.90,0.97,0.94),pore)*mix(0.33,1.,daylight),foam);
    }
    color+=vec3(.52,.95,1.03)*ripples.z*lit;
    // Wakes and footfalls, the lace of a breaking edge and tumbling crests.
    let stir=sea_stirred+hull.foam*1.3+foam*.85+.55*crest+.35*spectral_foam;
    color+=sea_plankton(p,stir*smoothstep(0.,.05,wade),t)*liquid;
    if ice>0.025 {
        let cracks=sea_cells(p*3.2+sea_noise(p*3.2)*0.4,4096).x;
        let hairline=1.0-smoothstep(0.014,0.055,cracks);
        let snow=deposition(surface.position).x*sea_noise(p*3.2);
        // It is thin and clear: a grey film on the dark water, white where it is cracked.
        let film_=mix(color,vec3(.36,.45,.48),.30+.25*sea_noise(p*1.6));
        let frozen=mix(film_,vec3(.86,.92,.94),max(hairline*.45,min(snow*1.6,1.)));
        color=mix(color,frozen*mix(0.34,1.0,daylight),ice);
    }
    let film=smoothstep(0.,0.035,wade)*receiver_fade*clipped_edge;
    return vec4(max(color,vec3(0.)),film*base.a*(1.-hull.exclusion));
}
