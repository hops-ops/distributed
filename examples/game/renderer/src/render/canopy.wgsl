// Used by the depth and colour passes. A tree's primary UV carries the
// height above its actual footing. Negative heights denote soft foliage.
// Stone and other shared materials leave the wind uniform disabled.
fn tree_batch()->bool {return u.custom[1].w>.5;}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let breeze=u.custom[1];
    if !tree_batch() {return p;}
    let wind=breeze.yz;
    let phase=breeze.x+dot(p.xz,vec2(.31,-.19));
    let lever=clamp((abs(uv.y)-.48)/5.72,0.,1.25);
    let flex=lever*lever;
    let gust=.56+.34*sin(phase)+.23*sin(phase*2.+p.y*.54);
    var shift=wind*flex*gust;
    var bend=-.08*dot(shift,shift);
    if uv.y<0. {
        // Gusts travel through a branch before its lighter leaf tips
        // respond. Cross-wind flutter and lift vanish in still air.
        let pulse=sin(phase*4.+p.x*4.7+p.z*3.8+p.y*2.4);
        let flutter=pulse*lever*.14;
        shift+=vec2(-wind.y,wind.x)*flutter;
        bend+=length(wind)*flutter*(.72+.28*n.y);
    }
    return p+vec3(shift.x,bend,shift.y);
}
