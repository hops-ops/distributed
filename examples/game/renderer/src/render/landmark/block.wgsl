// Houses of a town. The UV says where on the window of a bay this is, which reaches from -1 to
// 1 and from 0 to 1. The second one says whether there is one, and how bright it is at night.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    if absent() {return vec3(0.);}
    return before((u.model*vec4(p,1.)).xyz);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let there=arriving(s);
    let far=abs(vec2(s.uv.x,2.*s.uv.y-1.));
    let pixel=max(fwidth(s.uv)*vec2(1.,2.),vec2(1.e-4));
    if there<=0. {discard;}
    let ray=s.position-u.camera.xyz;
    let own=normalize(s.local_normal);
    // Once a window is finer than a pixel, about three tenths of a bay are.
    let blur=smoothstep(.8,2.4,max(pixel.x,pixel.y));
    let hole=clamp((1.-far)/pixel+.5,vec2(0.),vec2(1.));
    let pane=clamp((.86-far)/pixel+.5,vec2(0.),vec2(1.));
    let open=s.uv1.x*mix(hole.x*hole.y,.30,blur);
    let glass=s.uv1.x*mix(pane.x*pane.y,.24,blur);

    // Mud at the foot of a wall, and rain that ran down it.
    let run=vec2(s.position.x+s.position.z,.3*s.position.y)*1.3;
    let laid=sky_noise(select(run,s.position.xz*vec2(1.7,2.3),own.y>.3));
    let worn=(.80+.20*smoothstep(0.,2.5,s.position.y))*mix(.80,1.16,mix(laid,.25+.5*laid,step(.3,own.y)));
    var color=mix(s.color.rgb*worn,vec3(.50,.48,.43),open);
    color=mix(color,vec3(.085,.095,.100),glass);
    let load=clamp(climate.ground.x*1.4,0.,1.)*smoothstep(.25,.6,own.y);
    color=mix(color,vec3(.80,.86,.93),load);
    var lit=daylit(color,own,ray);
    lit+=glass*.16*overhead(reflect(normalize(ray),own));
    let night=1.-smoothstep(.07,.67,climate.sun.w);
    // The lamp hangs below the ceiling, and some have paler curtains.
    let lamp=mix(vec3(1.,.42,.12),vec3(1.,.62,.32),fract(s.uv1.y*37.))*s.uv1.y*(.45+.75*clamp(s.uv.y,0.,1.));
    lit+=lamp*night*glass;
    let end=climate.land.rgb+mix(.08,.3,climate.sun.w)*sunward(ray);
    return vec4(mix(lit,end,lost(length(ray),s.position.y)),there);
}
