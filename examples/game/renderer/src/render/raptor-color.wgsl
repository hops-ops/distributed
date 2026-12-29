fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let joint=round(s.uv.x);
    let vane=joint==1. || joint==2.;
    let side=abs(s.uv.x-joint)*2.5;
    let barb=s.uv.y*55.-side*8.;
    let width=fwidth(barb);
    let ridge=1.-smoothstep(.0,.047+fwidth(side),side);
    let fine=(.071*sin(6.283*barb)+.042*sin(10.17*barb))*(1.-smoothstep(.15,.74,width));
    let coverage=smoothstep(.29,.83,length(s.view_position));
    let dither=fract(52.9829189*fract(dot(floor(s.clip.xy),vec2(.06711056,.00583715))));
    if u.custom[4].y<.5 && coverage<=dither {discard;}
    if vane {return vec4(base.rgb*(1.+fine+ridge*.28),base.a);}
    return base;
}
