// The depth pass of a lamp. It has no `u.view`, but the last row of its matrix is the way
// that the light goes.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    let moved=vesper_deform(p,n,uv);
    // Only in a portrait hair has a shadow. A ribbon of src/hair.rs, along the normal, is as
    // wide across the light as its hairs are together. A single hair has none.
    if !STAGE || u.custom[7].x!=5. {return moved;}
    let light=vec3(u.matrix[0].z,u.matrix[1].z,u.matrix[2].z);
    let side=cross(n,light);
    let wide=uv.x+.01;
    return moved+.4*sign(wide)*max(abs(wide)-.0003,0.)*side/max(length(side),1.e-9);
}
fn shade(surface:VertexOut,base:vec4<f32>)->vec4<f32> {return base;}
