// The same for the temporal pass, which has neither the matrices of the figure nor the skin
// under its beard. While the mouth moves that has the motion of what is behind it.
fn deform(p:vec3f, n:vec3f, uv:vec2f) -> vec3f {
    return vesper_grown(p,n,uv,vec3(0.));
}
