// `custom[0]` holds which row of the pictures shows a building, how far they reach from its
// middle and how high (m), `custom[1]` the paint of its boards, `custom[2]` that of its roof
// and `custom[3]` that of its doors. Where `custom[4]` says, its boards are bricks. The normal of a corner is where that is in the building
// of the pictures, which may be smaller, or the mirror image of this one.
fn turned()->mat3x3<f32>{return mat3x3<f32>(u.model[0].xyz,u.model[1].xyz,u.model[2].xyz);}
fn squares()->vec3<f32>{let m=turned(); return vec3(dot(m[0],m[0]),dot(m[1],m[1]),dot(m[2],m[2]));}
fn outward(normal:vec3<f32>)->vec3<f32>{return normalize(turned()*(normal/squares()));}
// Nothing of it is drawn where the building itself is, and none down in the temple.
fn absent()->bool{return present(u.model[3].xyz)>=1.;}
// It stands in front of what it takes over from, where it hides just as much.
fn before(at:vec3<f32>)->vec3<f32>{
    let way=at-u.camera.xyz;
    return transpose(turned())*(u.camera.xyz+way*(1.-min(.5,2./length(way)))-u.model[3].xyz)/squares();
}
// The building itself turns into land with its room, so most of this comes in before half
// of that is lost.
fn arriving(s:VertexOut)->f32{
    let there=present(u.model[3].xyz);
    return 1.-there*there;
}
