// All that is built of pieces. Each fragment tells what it shows of its piece
// (`Cut`), and the file of its material how that looks (`Finish`). Then rain,
// moss and snow lie on all of them alike. A pattern belongs to the piece, so it
// stays on it when it falls.
@group(1) @binding(1) var s6k_atlas:texture_2d_array<f32>;
@group(1) @binding(2) var s6k_atlas_smp:sampler;
struct Cut {
    // Where on the piece, from its middle: along its longest, its second and
    // its thinnest side (m).
    q:vec3<f32>,
    // The same, but no two pieces have the same place: for noise.
    own:vec3<f32>,
    // The place on this face, along its longer side and across that (m), and
    // half of what it measures.
    on:vec2<f32>,
    half:vec2<f32>,
    // Which side of the piece the face is across: 0 is a short end, 1 a narrow
    // side, 2 a wide one, and 3 is a break.
    face:i32,
    // To the closest edge of the face, where the next piece may begin (m).
    edge:f32,
    // A random number of the piece.
    tone:f32,
    paint:i32,
    // How fresh it broke.
    fresh:f32,
    // How much the face looked up when it was built, and its height over the
    // ground (m).
    up:f32,
    high:f32,
    // 1 where it is out of the weather.
    inside:f32,
    // To the eye, and how large a pixel is there (m).
    away:f32,
    pixel:f32,
};
struct Finish {
    color:vec3<f32>,
    // How far it stands out (m), and how a facet leans.
    relief:f32,
    tilt:vec3<f32>,
    rough:f32,
    metal:f32,
};
var<private> face:vec3<f32>;
var<private> rough:f32;
var<private> metal:f32;
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
// 1 within `wide` of the edge of a face, and less where that is finer than a
// pixel.
fn joint(c:Cut,wide:f32)->f32{
    return (1.-smoothstep(wide-.5*c.pixel,wide+.5*c.pixel+.0008,c.edge))*min(1.,2.5*wide/c.pixel);
}
// How visible something of that size still is.
fn fine(c:Cut,size:f32)->f32{return 1.-smoothstep(.3,.9,c.pixel/size);}
fn finish(c:Cut,material:i32)->Finish{
    switch material {
        case 0,1,3: {return ashlar(c,material);}
        case 2,8,9: {return lumber(c,material);}
        case 4,7: {return polished(c,material);}
        case 5,6: {return brick(c,material);}
        case 10,11: {return lining(c,material);}
        case 13,14,15: {return roofing(c,material);}
        default: {return glazing(c,material);}
    }
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let code=i32(round(s.uv1.y));
    let dressed=code>=8192;
    let away=length(s.view_position);
    let pixel=max(length(fwidth(s.view_position))*.7,1.e-5);
    let close=1.-smoothstep(12.,34.,away);
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    let v=s.view_position;
    // Whoever is in the house sees its room, and not only a hole in its roof.
    let hero=indoors(vec3(climate.wonder.z,climate.house[1].x-1.,climate.wonder.w));
    let room=hero*(1.-smoothstep(2.7,3.4,length(v.xy)))*smoothstep(.2,1.1,climate.edge.z+v.z)*step(.25,climate.edge.z);
    // What one stands on stays.
    let floor=indoors(s.position)*(1.-smoothstep(.02,.10,s.position.y-climate.house[1].z));
    if dither<max(room,sight_mask(vec2(0.),0.,v))*(1.-step(.01,floor)) {discard;}

    let tone=s.color.r; let up=max(s.color.b,0.);
    let inside=1.-smoothstep(-.6,0.,s.color.b);
    var built=vec3(s.uv.x,s.uv.y,s.uv1.x);
    if dressed {built+=vec3(tone*17.3,fract(tone*7.3)*13.,fract(tone*3.7)*11.);}
    let grit=stone_grit(built,away);
    let damp=stone_noise(select(built,s.position,dressed),60.);
    // A break is only as fresh as the noise lets it be near its rim.
    let fresh=smoothstep(.30,.62,s.color.a+.35*(stone_noise(built,900.)-.5));
    let high=max(select(s.uv.y,s.color.g,dressed)-climate.ground.w,0.);
    var look:Finish;
    // How well moss takes hold.
    var bed=1.;
    if dressed {
        let side=code/8192-1;
        let q=vec3(s.uv,s.uv1.x);
        var on=q.xy;
        if side==0 {on=q.yz;} else if side==1 {on=q.xz;}
        let gap=s.uv2-abs(on);
        let paint=(code%8192)/32;
        let material=(code%8192)%32;
        let cut=Cut(q,built,on,s.uv2,side,min(gap.x,gap.y),tone,paint,fresh,up,high,inside,away,pixel);
        look=finish(cut,material);
        bed=select(.35,1.,material==0||material==1||material==3||material==5||material==6);
    } else {
        let kind=code;
        look=rubble(built,kind,s.color.g,tone,up,fresh,away,grit,damp);
        bed=select(1.,.8,kind==3);
    }
    var color=look.color;
    var relief=look.relief;
    rough=look.rough;
    metal=look.metal;
    // Moss keeps to the damp foot of the wall and to ledges.
    let outward=transpose(mat3x3(u.view[0].xyz,u.view[1].xyz,u.view[2].xyz))*normalize(s.normal);
    let settled=deposition(s.position+.12*outward);
    let foot=exp(-1.5*high)*step(.9,bed);
    let corner=select(s.color.g,0.,dressed);
    let moss=smoothstep(.56,.74,.62*damp+.22*foot+.26*up+.16*grit+.10*corner)*(1.-fresh)*(1.-inside)*bed;
    color=mix(color,mix(vec3(.060,.085,.022),vec3(.165,.215,.062),stone_noise(built,1500.)),.82*moss);
    relief+=.012*moss*close;
    rough=mix(rough,.95,moss);
    metal*=1.-moss;
    color*=1.-.38*settled.y;
    rough=mix(rough,.42,.75*settled.y);
    let n=normalize(normalize(s.normal)+(u.view*vec4(look.tilt,0.)).xyz);
    face=stone_face(n,s.view_position,relief,1.);
    let snow=settled.x*smoothstep(.35,.80,outward.y+.12*grit);
    rough=mix(rough,.80,snow);
    return vec4(mix(color,vec3(.79,.87,.95),.94*snow),1.);
}
fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
    var result=input;
    result.metalness=metal;
    result.normal=face*select(-1.,1.,dot(s.normal,input.normal)>=0.);
    // The moon is brighter here than a real one, and would glare on a floor.
    result.roughness=max(rough,.55*(1.-climate.sun.w));
    return without_sky(s,result,.6);
}
