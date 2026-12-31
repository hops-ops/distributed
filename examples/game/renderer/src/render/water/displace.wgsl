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
    let pool=pool_height(uv,contact_grid[0].x,climate.ground.w+stage.x);
    let depth=position.y+pool.x-climate.ground.w;
    let p=uv*40.0;
    let a=sea_band(p,0u).displacement;
    let b=sea_band(p,1u).displacement;
    let c=sea_band(p,2u).displacement;
    let history=shore_sample(uv);
    let local=saturate(pool.y);
    let ice=history.w*mix(1.,smoothstep(.015,.035,depth),local);
    let shoal=smoothstep(0.0,0.24,depth)*(1.0-ice*0.95);
    let horizontal=shoal*0.58*(1.-.8*local)*(a.yz+b.yz+c.yz*0.4);
    let world=(u.model*vec4(position.x+horizontal.x,0.,position.z+horizontal.y,1.)).xz;
    let hull=sea_hulls(world);
    let crest=(a.x+b.x+0.4*c.x+hull.height)*shoal+sea_contacts(p).x*(1.0-ice);
    let swash=sea_runup(p,weather.y,shore_rain(uv))*(1.0-smoothstep(0.04,0.23,depth))*(1.0-ice);
    let wave=(crest+swash*(1.-local))*(1.0-ice*0.8)*(1.-.76*local);
    let raised_depth=select(depth+wave,history.z,pool.y==0. && history.z>0.001 && depth+wave<history.z);
    // The mesh is always at the free surface. Only advancing swash
    // or retained water may climb onto a bank above that elevation.
    let displacement=raised_depth-depth;

    return vec3(position.x+horizontal.x,pool.x+displacement,position.z+horizontal.y);
}
