fn project_vertex(s:VertexOut,p:vec3<f32>)->VertexOut {
    var vertex=s;
    vertex.local_normal=vec3(vista_post.znx.y,vista_post.nyz);
    vertex.uv=vista_post.rock;
    vertex.uv1=vista_post.phase;
    vertex.uv2.x=vista_post.xy.y;
    return vertex;
}
