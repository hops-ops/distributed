// Phase-room lookup, eight weather words, 49 room headers with four
// stages, four cold values and 81 packed current vectors,
// followed by 40×40 packed shore histories per resident slot.
// Layout mirrors hydrology::shore::ShoreAtlas.
@group(1) @binding(1) var<storage,read> shore_data: array<u32>;
const SHORE_WEATHER:u32=1024u;
const SHORE_HEADERS:u32=1032u;
const SHORE_TILES:u32=5393u;
const SHORE_HEADER_WORDS:u32=89u;
fn shore_slot(cell:vec2<i32>)->i32 {
    let room=cell&vec2(31);
    return i32(shore_data[u32(room.x+room.y*32)])-1;
}
fn shore_cell(pixel:vec2<i32>)->vec4<f32>{
    let wrapped=((pixel%1280)+1280)%1280;
    let slot=shore_slot(wrapped/40);
    if slot<0 {return vec4(0.);}
    let local=wrapped%40;
    let sample=unpack4x8unorm(shore_data[SHORE_TILES+u32(slot*1600+local.y*40+local.x)]);
    return sample*vec4(1.,1.,.125,1.);
}
fn shore_sample(uv:vec2<f32>)->vec4<f32>{
    let p=uv*40.-.5;
    let i=vec2<i32>(floor(p));
    let f=fract(p);
    // The four neighbours share an atlas slot except on a room seam.
    let signed=i%1280;
    let wrapped=select(signed,signed+vec2(1280),signed<vec2(0));
    let local=wrapped%40;
    if all(local<vec2(39)) {
        let slot=shore_slot(wrapped/40);
        if slot<0 {return vec4(0.);}
        let n=SHORE_TILES+u32(slot*1600+local.y*40+local.x);
        let a=mix(unpack4x8unorm(shore_data[n]),unpack4x8unorm(shore_data[n+1u]),f.x);
        let b=mix(unpack4x8unorm(shore_data[n+40u]),unpack4x8unorm(shore_data[n+41u]),f.x);
        return mix(a,b,f.y)*vec4(1.,1.,.125,1.);
    }
    return mix(mix(shore_cell(i),shore_cell(i+vec2(1,0)),f.x),
               mix(shore_cell(i+vec2(0,1)),shore_cell(i+vec2(1,1)),f.x),f.y);
}
fn shore_quad(slot:i32,offset:u32)->vec4<f32>{
    let i=SHORE_HEADERS+u32(slot)*SHORE_HEADER_WORDS+offset;
    return vec4(bitcast<f32>(shore_data[i]),bitcast<f32>(shore_data[i+1u]),
                bitcast<f32>(shore_data[i+2u]),bitcast<f32>(shore_data[i+3u]));
}

fn current_node(slot:i32, p:vec2<u32>)->vec2<f32> {
    let i=SHORE_HEADERS+u32(slot)*SHORE_HEADER_WORDS+8u+p.y*9u+p.x;
    return unpack2x16snorm(shore_data[i])*3.;
}

// Shared physical XY m/s samples include all room edges. Interpolating
// the same edge nodes joins the flow across signed coordinates and wraps.
fn water_current(uv:vec2<f32>)->vec2<f32> {
    let slot=shore_slot(vec2<i32>(floor(uv)));
    if slot<0 {return vec2(0.);}
    let p=fract(uv)*8.;
    let i=min(vec2<u32>(floor(p)),vec2(7u));
    let f=p-vec2<f32>(i);
    return mix(mix(current_node(slot,i),current_node(slot,i+vec2(1u,0u)),f.x),
               mix(current_node(slot,i+vec2(0u,1u)),current_node(slot,i+vec2(1u,1u)),f.x), f.y);
}

// Height relative to datum and downhill gradient of the shared catchment.
// A phase wrap changes the address, never the physical sample.
fn water_stage(uv:vec2<f32>)->vec3<f32>{
    let slot=shore_slot(vec2<i32>(floor(uv)));
    if slot<0 {return vec3(0.);}
    let h=shore_quad(slot,0u);
    let f=fract(uv);
    let along=mix(h.xz,h.yw,f.x);
    return vec3(mix(along.x,along.y,f.y),mix(h.x-h.y,h.z-h.w,f.y)/40.,(along.x-along.y)/40.);
}

// The same rain envelope and cellular cosine as ecology::rain_at. Manual
// clear/rain/snow use the chosen atmospheric forcing uniformly; the live
// and travelling preview bands remain spatial in the whole water sheet.
fn shore_rain(uv:vec2<f32>)->f32{
    let width=bitcast<f32>(shore_data[SHORE_WEATHER+4u]);
    let peak=bitcast<f32>(shore_data[SHORE_WEATHER+5u]);
    if width<=0. {return peak;}
    let front=vec2(bitcast<f32>(shore_data[SHORE_WEATHER]),bitcast<f32>(shore_data[SHORE_WEATHER+1u]));
    let heading=vec2(bitcast<f32>(shore_data[SHORE_WEATHER+2u]),bitcast<f32>(shore_data[SHORE_WEATHER+3u]));
    let delta=uv*40.-front;
    let d=delta-1280.*round(delta/1280.);
    let live=bitcast<f32>(shore_data[SHORE_WEATHER+6u]);
    var across=dot(d,heading);
    var along=dot(d,vec2(-heading.y,heading.x));
    if live>.5 {
        let spacing=192.*3.6;
        let lane=4.*6.28318530718/.107;
        across-=spacing*floor(across/spacing+.5);
        along-=lane*floor(along/lane+.5);
    }
    across/=max(1.,width);
    let rain=peak*(1.-smoothstep(.16,1.,abs(across)))*(.62+.38*cos(abs(along)*.107+across*1.6));
    if live>.5 {
        let slot=shore_slot(vec2<i32>(floor(uv)));
        if slot>=0 {
            let cold=shore_quad(slot,4u);
            let f=fract(uv);
            let temperature=mix(mix(cold.x,cold.y,f.x),mix(cold.z,cold.w,f.x),f.y);
            return rain*(1.-temperature);
        }
    }
    return rain;
}
fn shore_atmospheric_wetness(uv:vec2<f32>)->f32{
    let width=bitcast<f32>(shore_data[SHORE_WEATHER+4u]);
    if width<=0. {return climate.haze.w;}
    // Bank water history supplies the lingering wet film after the local
    // shower has passed, independently of rain at the observer.
    return shore_rain(uv)*.84;
}

// The gameplay current blends the normal derivative of neighboring
// patches across a 3.2 m apron. Reuse that same gradient for the moving
// highlight field so no seam in the flow direction follows the room grid.
fn water_downhill(uv:vec2<f32>, local:vec2<f32>)->vec2<f32> {
    let f=fract(uv);
    let edge=abs(f-.5);
    var slope=local;
    if edge.x>.42 {
        let next=water_stage(uv+vec2(sign(f.x-.5),0.)).y;
        slope.x=mix(slope.x,next,.5*clamp((edge.x-.42)/.08,0.,1.));
    }
    if edge.y>.42 {
        let next=water_stage(uv+vec2(0.,sign(f.y-.5))).z;
        slope.y=mix(slope.y,next,.5*clamp((edge.y-.42)/.08,0.,1.));
    }
    return slope;
}
