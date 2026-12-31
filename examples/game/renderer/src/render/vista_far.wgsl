// The base and detail are disjoint. Both draws use identical vertices at
// their edges, including the normals from the full elevation field.
struct VistaPost {
    xy:vec2<f32>, znx:vec2<f32>, nyz:vec2<f32>, rock:vec2<f32>, phase:vec2<f32>
}
@group(1) @binding(1) var<storage,read> vista_base:array<VistaPost>;
@group(1) @binding(2) var<storage,read> vista_detail:array<VistaPost>;
@group(1) @binding(3) var<storage,read> vista_instances:array<vec2<u32>>;
var<private> vista_post:VistaPost;

// The rooms around the hero draw their own ground. A cliff there may stand lower than
// this coarse sheet, so its rim hangs down in front of the sky between the two.
fn deform(id:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let tile=vista_instances[u32(id.y)+vertex_instance_index];
    let i=u32(id.x);
    if i<BASE_POSTS {
        vista_post=vista_base[tile.x*BASE_POSTS+i];
    } else {
        vista_post=vista_detail[tile.y*DETAIL_POSTS+i-BASE_POSTS];
    }
    let p=vec3(vista_post.xy,vista_post.znx.x);
    return p-vec3(0.,select(0.,40.,ahead((u.model*vec4(p,1.)).xyz)<REACH-1.),0.);
}
fn ahead(p:vec3<f32>)->f32{return max(abs(p.x),abs(p.z));}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    // Level country is left to the horizon.
    if s.uv2.x==0. || ahead(s.position)<REACH-7.9 {discard;}
    let n=normalize(s.local_normal)*vec3(1.,1.,-1.);
    return vec4(palette_radiance(vista(s.uv1*40.,s.uv,s.position.y,n,s.position-u.camera.xyz)),1.);
}
