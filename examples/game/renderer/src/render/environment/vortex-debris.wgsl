struct Fragment {
    position:vec4<f32>,
    shape:vec4<f32>,
};
@group(1) @binding(1) var<storage,read> debris:array<Fragment>;
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let piece=debris[vertex_instance_index];
    let a=piece.shape.y;let b=piece.shape.z;
    let right=vec3(cos(a),sin(a)*sin(b),sin(a)*cos(b));
    let up=vec3(0.,cos(b),-sin(b));
    let size=piece.shape.x;
    let shape=vec2(uv.x,uv.y*2.-1.);
    return piece.position.xyz+size*(right*shape.x+up*shape.y*.58);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let piece=debris[s.instance_index];
    let p=vec2(s.uv.x,s.uv.y*2.-1.);
    let jagged=abs(p.x)+.76*abs(p.y+.14*sin(p.x*17.+piece.shape.w*32.));
    let alpha=(1.-smoothstep(.74,1.0,jagged))*piece.position.w;
    let face=.44+.56*abs(cos(piece.shape.y+piece.shape.z));
    let tone=mix(vec3(.20,.15,.10),vec3(.61,.45,.27),piece.shape.w);
    let light=.31+.69*climate.sun.w+.7*climate.optics.x;
    return vec4(tone*face*light,alpha);
}
