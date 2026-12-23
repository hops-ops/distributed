// Each body is authored x-forward, with a real peduncle and thin fin planes.
// The integral longitudinal UV identifies its formation member. All fish
// share a leader turn and retain individual depth, speed and tail phase.
fn fish_hash(x:f32)->f32{return fract(sin(x*173.19+0.71)*43758.5453);}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let school=u.custom[0];
    let id=floor(uv.x);let phase=school.z;
    let time=school.x;let radius=school.y;
    let heading=time*0.24+phase;
    let leader=vec2(cos(heading),sin(heading))*radius*0.48;
    let ring=sqrt((id+0.5)/max(1.,school.w));
    let group_angle=id*2.39996+heading*0.92;
    let formation=vec2(cos(group_angle),sin(group_angle))*radius*0.34*ring;
    let undulate=sin(time*1.45+id*1.31+phase)*0.055;
    let yaw=heading+1.570796+0.24*sin(group_angle-heading)+undulate;
    let longitudinal=fract(uv.x);
    let peduncle=pow(1.-smoothstep(0.02,0.57,longitudinal),1.9);
    var body=p;
    body.z+=sin(time*(8.2+fish_hash(id+phase)*2.4)-p.x*11.+id*1.4)*peduncle*0.12;
    if floor(uv.y)==1.0 && abs(p.z)>0.035 {
        let stroke=sin(time*5.1+id*0.71);
        body.y+=stroke*abs(p.z)*0.18;
        body.z*=0.92+0.12*stroke;
    }
    let fwd=vec2(cos(yaw),sin(yaw));
    let side=vec2(-fwd.y,fwd.x);
    let centre=leader+formation+fwd*undulate;
    let vertical=0.11*sin(group_angle*1.23+time*0.64)+0.035*sin(time*1.9+id);
    return vec3(centre.x+body.x*fwd.x+body.z*side.x,body.y+vertical,centre.y+body.x*fwd.y+body.z*side.y);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let fish=u.custom[1].x;
    let id=floor(s.uv.x);let t=fract(s.uv.x);let part=floor(s.uv.y);let angle=fract(s.uv.y);
    let light=0.43+0.57*climate.sun.w;
    var c=s.color.rgb;
    if part<0.5 {
        if fish<0.5 {
            // Tang: blue body, narrow dark saddle and yellow caudal fin.
            let saddle=smoothstep(0.45,0.63,t)*(1.-smoothstep(0.74,0.91,t))*smoothstep(0.09,0.30,abs(angle-0.5));
            c=mix(c,vec3(0.035,0.11,0.27),saddle*0.68);
        }else if fish<1.5 {
            // Butterflyfish: distinct pale flank with several dark bars.
            let stripe=1.-smoothstep(0.28,0.52,abs(sin(t*32.+angle*2.1)));
            let eye_bar=smoothstep(0.72,0.78,t)*(1.-smoothstep(0.83,0.88,t));
            c=mix(c,vec3(0.09,0.15,0.13),max(stripe*0.48,eye_bar*0.75));
        }else if fish<2.5 {
            let band=pow(max(0.,sin(angle*17.+t*9.)),4.);
            c=mix(c,vec3(0.15,0.62,0.71),band*0.35);
        }else if fish<3.5 {
            let line=smoothstep(0.21,0.27,angle)*(1.-smoothstep(0.30,0.37,angle));
            c=mix(c,vec3(0.92,0.17,0.36),line*0.61);
        }else{
            let spots=fish_hash(floor(t*33.)+57.*floor(angle*19.));
            let mark=step(0.79,spots)*smoothstep(0.04,0.23,abs(angle-0.5));
            c=mix(c,vec3(0.07,0.19,0.17),mark*0.48);
            if fish>4.5{
                let side_line=exp(-pow((angle-0.25)*15.,2.))+exp(-pow((angle-0.75)*15.,2.));
                c=mix(c,vec3(0.72,0.41,0.39),side_line*0.29);
            }
        }
        let shimmer=pow(max(0.,sin(angle*6.283+u.custom[0].x*0.91+id*0.28)),7.)*0.20;
        c+=vec3(0.37,0.59,0.67)*shimmer;
    }
    let fins=select(1.,0.86,part>0.5&&part<1.5);
    return vec4(max(vec3(0.01),c*light*fins),1.);
}
