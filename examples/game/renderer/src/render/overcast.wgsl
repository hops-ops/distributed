// How much of the sun the clouds take from places on the ground around the eye. The
// clouds are in the pages already, by the way in which one sees them: so look from
// each place along the light, up to their height, and then ask what is seen there.
struct Frame {
    start:vec4<f32>, // from the eye to the first place of both maps XZ
    sun:vec4<f32>, // the way to it, how much the clouds matter
    pages:vec4<f32>, // as `dome` in climate.wgsl, but how high the clouds are
    // Page capture displacement and reference layer height above the eye.
    seen:array<vec4<f32>,2>,
}
@group(0) @binding(0) var<uniform> frame:Frame;
@group(0) @binding(1) var<storage,read> sky_pages:array<u32>;
@group(0) @binding(2) var<storage,read_write> field:array<u32>;

fn hidden_by(page:f32,way:vec3<f32>,offset:vec3<f32>)->f32 {
    return projected_cloud(way,offset,u32(page)).a;
}
fn taken(cell:vec2<u32>,map:u32)->f32 {
    let place=vec2<f32>(cell);
    let way=select(frame.start.xy+OVERCAST_STEPS.x*place,frame.start.zw+OVERCAST_STEPS.y*place,map==1u);
    let at=way+frame.sun.xz*frame.pages.w/frame.sun.y;
    let there=vec3(at.x,frame.seen[0].w,at.y);
    let hidden=mix(hidden_by(frame.pages.x,there,frame.seen[0].xyz),hidden_by(frame.pages.y,there,frame.seen[1].xyz),frame.pages.z);
    // Nothing ends where the wide map does. Some light gets through every cloud.
    let rim=min(place,f32(OVERCAST_SIDE-1u)-place);
    return .88*frame.sun.w*hidden*select(1.,smoothstep(0.,6.,min(rim.x,rim.y)),map==1u);
}
@compute @workgroup_size(8,8,1)
fn main(@builtin(global_invocation_id) id:vec3<u32>){
    let first=vec2(4u*id.x,id.y);
    field[OVERCAST_START+(id.z*OVERCAST_SIDE+id.y)*OVERCAST_SIDE/4u+id.x]=pack4x8unorm(vec4(
        taken(first,id.z),taken(first+vec2(1u,0u),id.z),taken(first+vec2(2u,0u),id.z),taken(first+vec2(3u,0u),id.z)));
}
