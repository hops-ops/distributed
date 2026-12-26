// Stamp CC and the three-digit district ID into the plate. The 3×5
// glyphs run from zero to nine, followed by C and the dash.
fn registration(uv:vec2<f32>,number:u32)->vec3<f32> {
    let glyphs=array<u32,12>(
        0x7b6fu, 0x749au, 0x73e7u, 0x79e7u, 0x49edu, 0x79cfu,
        0x7bcfu, 0x4927u, 0x7befu, 0x79efu, 0x724fu, 0x1c0u
    );
    let ink=vec3(.009,.015,.023);
    let paper=vec3(.77,.758,.647);
    if uv.x<.093 {return vec3(.009,.065,.221);}
    let p=(uv-vec2(.14,.164))*vec2(28.3,7.5);
    if any(p<vec2(0.)) || any(p>=vec2(23.,5.)) {return paper;}
    let place=u32(p.x)/4u;
    let text=array<u32,6>(10u,10u,11u,number/100u,number/10u%10u,number%10u);
    let col=u32(p.x)%4u;
    let bit=u32(p.y)*3u+col;
    return select(paper,ink,col<3u && ((glyphs[text[place]]>>bit)&1u)!=0u);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    // The driver's eye is behind the windscreen, looking out over the bonnet.
    let finish=i32(round(s.uv.y));
    if u.custom[2].z>.5 && (finish==3 || length(s.view_position)<.32) {discard;}
    if finish==9 {return vec4(registration(s.color.rg,u32(abs(u.custom[2].w))),1.);}
    if finish==4 || finish==5 || finish==6 || finish==8 || finish==10 {
        return vec4(base.rgb*.19,base.a);
    }
    return base;
}
