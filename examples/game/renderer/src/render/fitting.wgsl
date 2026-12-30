// The paper behind the figure: lit, shaded and shadowed as the figure is, by the same lamps.
fn deform(position:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return position;}
fn shade(surface:VertexOut,base:vec4<f32>)->vec4<f32>{return base;}
fn transform_surface(s:VertexOut,base:LitSurface)->LitSurface{
    // The figure is too far from the wall to keep the light of the room off it.
    let floor=(vec4(base.normal,0.)*u.view).y;
    if floor<.01 {return base;}
    var m=without_sky(s,base,1.);
    m.light_map*=floor;
    return m;
}
fn transform_output(value:vec4<f32>)->vec4<f32>{return vec4(value.rgb,1.);}
