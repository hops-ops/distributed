// The inside of a cave, shared by its rock, its crystals and its pool. Places
// are in metres in the frame of the room, with Y up and Z where the room has Y.
const TAU=6.2831853;
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn hash3(p:vec3<f32>)->f32{
    var q=fract(p*.1031);
    q+=dot(q,q.zyx+31.32);
    return fract((q.x+q.y)*q.z);
}
// Smooth noise from 0 to 1, and its slope.
fn rough(p:vec3<f32>)->vec4<f32>{
    let i=floor(p); let f=fract(p);
    let w=f*f*(3.-2.*f); let dw=6.*f*(1.-f);
    let e=vec2(0.,1.);
    let a=hash3(i); let b=hash3(i+e.yxx); let c=hash3(i+e.xyx); let d=hash3(i+e.yyx);
    let g=hash3(i+e.xxy); let h=hash3(i+e.yxy); let k=hash3(i+e.xyy); let l=hash3(i+e.yyy);
    let x=mix(vec4(a,c,g,k),vec4(b,d,h,l),w.x);
    let y=mix(x.xz,x.yw,w.y);
    let across=vec4(b-a,d-c,h-g,l-k);
    let side=mix(across.xz,across.yw,w.y);
    return vec4(mix(y.x,y.y,w.z),dw*vec3(mix(side.x,side.y,w.z),mix(x.y-x.x,x.w-x.z,w.z),y.y-y.x));
}
fn noise3(p:vec3<f32>)->f32{return rough(p).x;}
// The colour of crystal around a place, as in architecture/cavity.rs.
fn tint(p:vec3<f32>)->vec3<f32>{
    let at=p.xz+vec2(0.,3.);
    let q=at/(3.+length(at));
    let w=exp(4.*vec3(-q.x,dot(q,vec2(.5,.866)),dot(q,vec2(.5,-.866))));
    return (vec3(.20,.80,.97)*w.x+vec3(.95,.34,.86)*w.y+vec3(1.,.52,.20)*w.z)/(w.x+w.y+w.z);
}
// The shaft of light: `custom[0]` has where it lands, how strong it is, and
// its lower and upper end in `custom[1]`.
fn shaft_axis(y:f32)->vec2<f32>{return u.custom[0].xy+vec2(.16,-.07)*(y-u.custom[1].x);}
fn shaft_width(y:f32)->f32{return 1.35-.055*(y-u.custom[1].x);}
fn beam(p:vec3<f32>)->f32{
    let d=length(p.xz-shaft_axis(p.y))/shaft_width(p.y);
    return u.custom[0].z*exp(-d*d*2.4);
}
// The air of the cave is dark and a little blue.
fn cave_haze(c:vec3<f32>,away:f32)->vec3<f32>{
    return mix(vec3(.010,.018,.034),c,exp(-away*.012));
}
// The room is mirrored in Z.
fn inward(v:vec3<f32>)->vec3<f32>{return v*vec3(1.,1.,-1.);}
