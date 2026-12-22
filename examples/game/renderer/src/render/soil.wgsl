fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{return p;}
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let p=s.position.xz;
    let mottling=sin(p.x*.7854+p.y*1.571)+sin(p.y*.94248-p.x*.47124);
    let wet=climate.haze.w;
    let frost=smoothstep(.18,.96,climate.ground.x+.12*mottling);
    let ground=base.rgb*(1.12+.07*mottling-.22*wet);
    return vec4(mix(ground,vec3(.78,.86,.93),frost*.79),base.a);
}
