// Falling water, and the foam where it plunges in. It runs clear over the edge, as a skin
// that one sees the rock through, tears into ropes and threads, and is white where there is
// air in it. Three such sheets fall one before the other.
var<private> face:vec3<f32>;
var<private> rough:f32=.5;
// How much of what is clear mirrors the sky.
var<private> gloss:f32=0.;
var<private> relief:f32=0.;
fn fall_hash(p:vec2<f32>)->f32{
    let cell=vec2<i32>(p);
    var h=(bitcast<u32>(cell.x)*0x9e3779b9u) ^ (bitcast<u32>(cell.y)*0x85ebca6bu);
    h=(h^(h>>16u))*0x7feb352du;
    h=(h^(h>>15u))*0x846ca68bu;
    return f32((h^(h>>16u))>>8u)/16777216.;
}
fn fall_noise(p:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let u=f*f*(3.-2.*f);
    return mix(mix(fall_hash(i),fall_hash(i+vec2(1.,0.)),u.x),mix(fall_hash(i+vec2(0.,1.)),fall_hash(i+1.),u.x),u.y);
}
// Seconds since the water here left the edge, less the time: the same all the way down
// for the same water. The first sixth of a sheet runs over the shelf.
fn born(v:f32,t:f32)->f32{return .86*(v-.16)-t;}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let state=u.custom[0];let shape=u.custom[1];
    if shape.w>.5 {
        let q=uv*2.-1.;
        let high=heaved(length(q));
        // The smaller heads are a matter of light and shade.
        if high<.004 {return p+vec3(0.,state.y,0.);}
        return p+vec3(0.,state.y+high*churned(q*shape.z*1.22,state.z,.03).x,0.);
    }
    let t=uv.y;let liquid=1.-state.x;
    let fill=sqrt(clamp(u.custom[2].x,0.,1.));
    let width=.43+.06*sin(t*3.14159)+.17*t*t*t;
    let taper=(2.*uv.x-1.)*shape.z*width*(1.-fill)*.83;
    let bend=fall_noise(vec2(uv.x*6.3,born(t,state.z)*3.1))-.5;
    let sway=.09*bend*t*liquid-taper;
    return p+vec3(-shape.y*sway,state.y*t*t+fill*.05*(1.-t),shape.x*sway);
}
// Water that is thrown up holds so much air that it is white: round heads that run into
// one another, from the size of an arm down to that of a fingertip, and turn over all the
// time. After the churned water of Overclock.js, https://github.com/Cookiebubba/Overclock.js
// (MIT, Copyright (c) 2026 The engine contributors).
fn heads(p:vec2<f32>)->f32{
    let corner=floor(p);
    var sum=0.;
    for(var k=0;k<9;k++){
        let cell=corner+vec2(f32(k%3-1),f32(k/3-1));
        let r=fall_hash(cell);
        let d=p-cell-.15-.7*vec2(fract(r*57.),fract(r*1031.));
        let size=.5+.45*fract(r*311.);
        let b=size*max(1.-dot(d,d)/(size*size),0.);
        sum+=b*b;
    }
    return sqrt(sum);
}
// How high they stand and how much light gets down between them, for pixels so `fine`.
// They drift away from the middle: a picture of them starts over before it is drawn out,
// and one of two is always fresh.
fn churned(p:vec2<f32>,t:f32,fine:f32)->vec2<f32>{
    var all=vec2(0.);
    for(var k=0;k<2;k++){
        let age=t*.95+.5*f32(k);
        let turn=floor(age);
        let share=smoothstep(.2,.8,1.-abs(2.*fract(age)-1.));
        if share<=0. {continue;}
        let at=p*(1.-.5*(fract(age)-.5))+vec2(17.3,31.7)*(turn-64.*floor(turn/64.))+53.*f32(k);
        // Eddies fold the large ones; what is no bigger than a drop is round.
        let bend=.16*vec2(fall_noise(at*2.3),fall_noise(at.yx*2.3+31.))
            +.05*vec2(fall_noise(at*7.1+5.),fall_noise(at.yx*7.1+47.));
        var high=0.; var light=1.; var n=3.1; var part=.52;
        for(var i=0;i<4;i++){
            // What is smaller than a pixel has its mean.
            let seen=1.-smoothstep(.08,.20,fine*n);
            var one=.55;
            if seen>0. {one=mix(.55,heads((select(at,at.yx,(i&1)==1)+bend/f32(1+i*i))*n+9.*f32(i)),seen);}
            high+=part*one;
            // Light wanders some centimetres through water so full of air: nothing
            // between the heads is dark.
            light*=mix(.56,1.,smoothstep(.05,.70,one));
            n*=2.5; part*=.5;
        }
        all+=share*vec2(high,light);
    }
    return all;
}
// Where the water comes down it heaves.
fn heaved(r:f32)->f32{return .34*exp(-4.5*r*r)*clamp(u.custom[2].y,0.,1.)*(1.-u.custom[0].x);}
fn plunge(s:VertexOut,fine:f32)->vec4<f32>{
    let state=u.custom[0];
    let delivery=clamp(u.custom[2].y,0.,1.);
    let q=s.uv*2.-1.;
    let r=length(q);
    let p=q*u.custom[1].z*1.22;
    let water=churned(p,state.z,fine);
    let high=water.x;
    // It boils where the water comes down, and further out the heads are islands.
    let boil=exp(-r*r*5.);
    // Less water makes less foam, not thinner foam.
    let rank=high-.55+1.1*boil-.42*smoothstep(.25,1.,r)-.45*(1.-delivery);
    let dense=smoothstep(-.05,.16,rank)*smoothstep(0.,.12,delivery)*(1.-state.x);
    relief=(1.3*heaved(r)+.09)*high;
    rough=.7;
    // Between them the water is pale with the air in it, and gets less light.
    let color=mix(vec3(.34,.47,.46),vec3(.66,.70,.71),smoothstep(-.02,.30,rank))*mix(water.y,1.,.35*boil);
    return vec4(color,clamp(.94*dense+.18*state.w*boil,0.,.95)*(1.-smoothstep(.72,1.,s.color.x)));
}
fn torn(s:VertexOut,fine:f32)->vec4<f32>{
    let state=u.custom[0];
    let v=s.uv.y;
    let sheet=s.color.y*17.;
    let wide=u.custom[1].z;
    let x=(s.uv.x-.5)*wide*1.1+wide*313.+sheet;
    let when=born(v,state.z);
    let down=smoothstep(.16,1.,v);
    // The rock at the edge parts it, always at the same places.
    let part=fall_noise(vec2(x*3.6,4.));
    let bend=(fall_noise(vec2(x*4.1,when*3.1))-.5)*(.3+down);
    let ropes=fall_noise(vec2(x*13.+3.2*bend,when*9.));
    let threads=fall_noise(vec2(x*37.+6.*bend+1.6*ropes,when*21.));
    let drops=mix(fall_noise(vec2(x*105.+9.*bend,when*47.)),.5,smoothstep(.004,.012,fine));
    let water=.42*ropes+.33*threads+.25*drops+.62*(part-.5);
    // It holds together at first. The less there is, the sooner it tears.
    let supply=clamp(u.custom[2].x,0.,1.);
    let least=mix(.16,.47,pow(down,.7))+.12*(1.-supply)+.10*smoothstep(.88,1.,v);
    let holds=smoothstep(least-.05,least+.09,water);
    // At the foot it goes over into the foam.
    let sides=smoothstep(0.,.03+.06*ropes,s.uv.x)*(1.-smoothstep(.97-.06*ropes,1.,s.uv.x))
        *(1.-smoothstep(.93,1.,v+.06*(ropes+drops-1.)));
    let ice=state.x>.20 && fall_noise(vec2(s.uv.x*21.,wide*3.17))<state.x*.86;
    if ice || state.x>.87 {return vec4(0.);}
    let white=smoothstep(.42,.72,.38*ropes+.34*threads+.28*drops+.34*down-.10);
    relief=.030*ropes+.008*threads;
    gloss=1.-white;
    rough=mix(.10,.65,white);
    let eye=abs(dot(normalize(s.normal),normalize(s.view_position)));
    let skin=.10+.75*pow(1.-eye,3.);
    let color=mix(vec3(.030,.048,.044),vec3(.80,.85,.87)*(.55+.35*threads+.35*ropes),white);
    return vec4(color,holds*sides*mix(skin,.80,white)*mix(.55,1.,down));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let fine=max(length(dpdx(s.position)),length(dpdy(s.position)));
    if faded(s) {discard;}
    translucent=u.custom[1].w<.5;
    face=normalize(s.normal);
    face*=select(-1.,1.,dot(face,s.view_position)<0.);
    let up=(u.view*vec4(0.,1.,0.,0.)).xyz;
    var look=vec4(0.);
    if u.custom[1].w>.5 {look=plunge(s,fine); face=up;}
    else {look=torn(s,fine);}
    face=stone_face(face,s.view_position,relief,1.);
    if look.a<select(.10,.01,u.custom[1].w>.5) {discard;}
    // Light goes through what is white, and comes out on every side.
    let sun=(u.view*vec4(climate.sun.xyz,0.)).xyz;
    face=normalize(face+select(1.-gloss,.15,u.custom[1].w>.5)*(.5*up+.7*sun));
    return look;
}
fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
    var result=input;
    result.normal=face;
    result.roughness=rough;
    if gloss>0. {
        let ray=reflect(normalize(s.position-u.camera.xyz),normalize((vec4(face,0.)*u.view).xyz));
        result.emissive+=.30*gloss*linear(behind(ray));
    }
    return without_sky(s,result,.6);
}
