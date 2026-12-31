// Light without a surface: the lamps of the halls, and the signs cut into the
// stones of a portal.
fn lamp_sheet()->bool{return u.custom[0].x>.5;}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    if !lamp_sheet() {return p;}
    // Cards face the eye. The room that holds them is mirrored in Z.
    let right=vec3(u.view[0].x,u.view[1].x,-u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,-u.view[2].y);
    return p+(right*uv.x+up*(2.*uv.y-1.))*u.custom[0].y;
}
fn line(p:vec2<f32>,a:vec2<f32>,b:vec2<f32>)->f32{
    let ab=b-a;
    return length(p-a-ab*clamp(dot(p-a,ab)/max(dot(ab,ab),.001),0.,1.));
}
fn roll(p:vec2<f32>)->f32{
    var q=fract(p.xyx*.1031);
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let t=climate.field.x;
    if lamp_sheet() {
        let r=length(vec2(s.uv.x,2.*s.uv.y-1.))*u.custom[0].y;
        let flicker=1.+.06*sin(t*7.+s.color.x*20.)+.04*sin(t*13.+s.color.y*20.);
        let fade=smoothstep(u.custom[0].y,u.custom[0].y*.4,r);
        let haze=exp(-distance(s.position,u.camera.xyz)*.017);
        return palette_output(vec4(vec3(1.,.68,.36)*(smoothstep(.30,.20,r)*7.+.16/(r*r+.10)*fade)*flicker*haze,1.));
    }
    // One sign a stone: a few strokes on a three by three grid.
    let cell=s.uv.x;
    let stone=floor(cell);
    let g=vec2(fract(cell)-.5,s.uv.y-.5)*2.6;
    var sign_=9.;
    for(var i=0;i<4;i++){
        let k=f32(i);
        let a=floor(vec2(roll(vec2(stone,k)),roll(vec2(stone+3.,k)))*2.99)-1.;
        let b=floor(vec2(roll(vec2(stone+7.,k)),roll(vec2(stone+11.,k)))*2.99)-1.;
        sign_=min(sign_,line(g,a*.55,b*.55));
    }
    let blur=max(fwidth(g.x),.01);
    let pulse=.55+.45*sin(t*1.6-stone*.9);
    return palette_output(vec4(u.custom[3].rgb*(smoothstep(.09+blur,.09-blur,sign_)*1.6+.22*exp(-sign_*6.))*pulse*.8,1.));
}
