// Camera-facing TsubuNova combat cards. One instance is one confirmed hit.
// The atlas is premultiplied, stacked as two 8x8 sheets of 128 px tiles.
struct Hit {
    pose: vec4<f32>, // world XYZ, age 0..1
    look: vec4<f32>, // sheet, frame, size in metres, opacity
};
@group(1) @binding(0) var<storage,read> hits: array<Hit>;
@group(1) @binding(1) var atlas: texture_2d<f32>;
@group(1) @binding(2) var atlas_sampler: sampler;

fn camera_right()->vec3<f32>{return vec3(u.view[0].x,u.view[1].x,u.view[2].x);}
fn camera_up()->vec3<f32>{return vec3(u.view[0].y,u.view[1].y,u.view[2].y);}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let hit=hits[vertex_instance_index];
    let across=uv.x;
    let up=uv.y*2.-1.;
    return hit.pose.xyz+(camera_right()*across+camera_up()*up)*hit.look.z;
}

fn tile_uv(sheet:f32,frame:f32,uv:vec2<f32>)->vec2<f32>{
    let i=floor(clamp(frame,0.,63.)+0.5);
    let col=i-8.*floor(i/8.);
    let row=floor(i/8.);
    // Half-texel inset keeps bilinear samples inside the tile.
    let local=vec2(uv.x*0.5+0.5,1.-uv.y);
    let inset=0.5/128.;
    let cell=local*(1.-2.*inset)+inset;
    let stacked=vec2(col+cell.x, row+sheet*8.+cell.y);
    return stacked/vec2(8.,16.);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let hit=hits[s.instance_index];
    let sample=textureSample(atlas,atlas_sampler,tile_uv(hit.look.x,hit.look.y,s.uv));
    if sample.a<0.012 { discard; }
    // Premultiplied over. Lift the authored glow so a dark room still reads.
    let fade=hit.look.w*smoothstep(1.,0.82,hit.pose.w);
    let lit=sample.rgb*fade*1.12;
    return vec4(lit,sample.a*fade);
}
