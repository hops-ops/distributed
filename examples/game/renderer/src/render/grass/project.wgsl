// Pass the curved surface and its per-blade pigment to the pixel shader.
fn project_vertex(s:VertexOut,p:vec3<f32>)->VertexOut {
    var vertex = s;
    vertex.color = blade_tint;
    vertex.local_normal = blade_normal;
    vertex.uv.y = blade_t;
    if p.y>=0. {vertex.uv = vec2(0.,.83+.17*abs(s.uv.y));}
    return vertex;
}
