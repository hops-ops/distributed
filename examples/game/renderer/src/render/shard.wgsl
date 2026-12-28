// A crystal as `Shard` in distributed_game_world::architecture makes it. Every corner
// tells its foot, axis, width, length and hue, and from those a ray inside finds its
// way out without a search.
const TURN=6.2831853;
struct Shard{foot:vec3<f32>,axis:vec3<f32>,side:vec3<f32>,third:vec3<f32>,wide:f32,tall:f32,hue:f32,phase:f32}
fn shard(s:VertexOut)->Shard{
    var g:Shard;
    let step=floor(s.uv.x*.5);
    g.foot=s.color.rgb;
    g.axis=vec3(s.uv1.x,sign(s.uv.y)*sqrt(max(0.,1.-dot(s.uv1,s.uv1))),s.uv1.y);
    g.side=normalize(cross(g.axis,vec3(.31,.17,.93)));
    g.third=cross(g.axis,g.side);
    g.wide=s.uv.x-2.*step;
    g.tall=abs(s.uv.y);
    g.hue=step/31.;
    g.phase=dot(g.foot,vec3(7.1,3.7,5.3));
    return g;
}
// The way out of a face, and how far behind it a place is: six sides, then six slopes.
fn shard_face(g:Shard,k:i32,q:vec3<f32>)->vec4<f32>{
    let a=f32(k%6)*TURN/6.;
    let out_=g.side*cos(a)+g.third*sin(a);
    let uneven=sin(g.phase+2.4*f32(k));
    if k<6 {return vec4(out_,g.wide*(1.+.18*uneven)-dot(q,out_));}
    let n=.788*out_+.616*g.axis;
    return vec4(n,.616*g.tall+g.wide*select(.05*uneven,.26,k%2==1)-dot(q,n));
}
// The face that a ray from inside leaves by, and how many metres away it is.
fn leave(g:Shard,q:vec3<f32>,d:vec3<f32>)->vec4<f32>{
    var best=vec4(0.,0.,0.,1.e3);
    for(var k=0;k<12;k++){
        let face=shard_face(g,k,q);
        let toward=dot(d,face.xyz);
        if toward>1.e-4 && face.w<best.w*toward {best=vec4(face.xyz,max(face.w,0.)/toward);}
    }
    return best;
}
// The face that a place lies on, and how far from there the next one is.
fn nearest(g:Shard,q:vec3<f32>)->vec4<f32>{
    var best=vec4(0.,0.,0.,1.e3);
    var next=1.e3;
    for(var k=0;k<12;k++){
        let face=shard_face(g,k,q);
        if face.w<best.w {next=best.w; best=face;} else {next=min(next,face.w);}
    }
    return vec4(best.xyz,next);
}
