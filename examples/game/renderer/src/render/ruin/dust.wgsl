// What flies when stone breaks: lime dust that swells and drifts off, and chips
// that jump out of it. All of it follows from the time since the blow.
// custom[0]: when that was, how large, how high above the ground, a number.
const LASTS:f32=2.8;
fn puff_age()->f32{return climate.field.x-u.custom[0].x;}
fn puff_card(r:vec3<f32>)->vec3<f32>{return fract(r*vec3(1.,7.13,3.71)+u.custom[0].w*vec3(1.7,.61,2.3));}
fn deform(r:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let age=max(puff_age(),0.);
    let size=u.custom[0].y;
    let k=puff_card(r);
    let turn=6.2832*k.x;
    let out=vec3(cos(turn),0.,sin(turn));
    var at=vec3(0.);
    var wide=0.;
    var spin=turn;
    if r.x<.6 {
        let spread=1.-exp(-3.4*age);
        at=size*(out*(.18+.75*k.y)*spread+vec3(0.,(k.z-.35)*.7*spread,0.));
        at+=age*vec3(.10*climate.field.y,.10-.05*age,0.);
        wide=size*(.16+.62*spread*(.6+.6*k.z));
        spin+=(k.y-.5)*age;
    } else {
        // It comes down where the ground is, and lies there.
        let up=1.1+2.6*k.y;
        let drop=u.custom[0].z;
        let lands=(up+sqrt(up*up+19.62*max(drop,0.)))/9.81;
        let t=min(age,lands);
        at=out*(.5+1.7*k.z)*t+vec3(0.,up*t-4.905*t*t,0.);
        wide=(.010+.020*k.y*k.z)*smoothstep(LASTS,LASTS-.5,age);
        spin+=14.*(k.y-.3)*t;
    }
    let c=vec2(uv.x,2.*uv.y-1.);
    let q=vec2(c.x*cos(spin)-c.y*sin(spin),c.x*sin(spin)+c.y*cos(spin));
    // The frame of a room runs the other way along z.
    return at+wide*(camera_right()*q.x+camera_up()*q.y)*vec3(1.,1.,-1.);
}
fn puff_hash(p:vec2<f32>)->f32{return fract(sin(dot(p,vec2(127.1,311.7)))*43758.55);}
fn puff_noise(p:vec2<f32>)->f32{
    let i=floor(p); let f=fract(p); let h=f*f*(3.-2.*f);
    return mix(mix(puff_hash(i),puff_hash(i+vec2(1.,0.)),h.x),mix(puff_hash(i+vec2(0.,1.)),puff_hash(i+1.),h.x),h.y);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let age=puff_age();
    if age<0. || age>LASTS {discard;}
    let c=vec2(s.uv.x,2.*s.uv.y-1.);
    let day=climate.sun.w;
    let sun=climate.solar.rgb*climate.solar.w*sunbeam(s.position);
    let sky=mix(vec3(.030,.038,.056),vec3(.62,.65,.70),day);
    // A card's own numbers, as `cards` rolled them.
    if s.color.r<0. {
        // Chips are broken shapes, not squares.
        let edge=abs(c.x)*.9+abs(c.y+.35*c.x)*.75;
        if edge>.8 {discard;}
        return vec4(vec3(.52,.42,.31)*(.6*sky+.55*sun),1.);
    }
    let seed=s.color.gb*31.;
    let wisp=puff_noise(c*1.7+seed)*.65+puff_noise(c*4.1+seed.yx+.3*age)*.35;
    let body=max(1.-dot(c,c),0.);
    let near=smoothstep(.25,1.1,length(s.view_position));
    let alpha=near*smoothstep(0.,.05,age)*pow(1.-age/LASTS,1.7)*.50*body*smoothstep(.22,.80,wisp*(.45+.8*body));
    let color=vec3(.80,.755,.68)*(sky+.40*sun);
    return vec4(color*alpha,alpha);
}
