// `custom[0]` holds which row of the pictures shows a building, how far they reach from its
// middle and how high (m). The normal of a corner is where that is in the building.
fn turned()->mat3x3<f32>{return mat3x3<f32>(u.model[0].xyz,u.model[1].xyz,u.model[2].xyz);}
// Nothing of it is drawn where the building itself is, and none down in the temple.
fn absent()->bool{return present(u.model[3].xyz)>=1.;}
// It stands in front of what it takes over from, where it hides just as much.
fn before(at:vec3<f32>)->vec3<f32>{
    let way=at-u.camera.xyz;
    return transpose(turned())*(u.camera.xyz+way*(1.-min(.5,2./length(way)))-u.model[3].xyz);
}
// The building itself turns into land with its room, so most of this comes in before half
// of that is lost.
fn arriving(s:VertexOut)->f32{
    let there=present(u.model[3].xyz);
    return 1.-there*there;
}
