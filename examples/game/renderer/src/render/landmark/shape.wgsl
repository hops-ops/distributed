// `custom[0]` holds which row of the pictures shows a building, how far they reach from its
// middle and how high (m). The normal of a corner is where that is in the building.
fn turned()->mat3x3<f32>{return mat3x3<f32>(u.model[0].xyz,u.model[1].xyz,u.model[2].xyz);}
// Nothing of it is drawn before the building itself is lost, and none down in the temple.
fn absent()->bool{
    return distance(u.model[3].xyz,u.camera.xyz)+1.5*u.custom[0].y<climate.fog.x || climate.caves[0].z>1.5;
}
// It stands in front of what it takes over from, where it hides just as much.
fn before(at:vec3<f32>)->vec3<f32>{
    let way=at-u.camera.xyz;
    return transpose(turned())*(u.camera.xyz+way*(1.-min(.5,2./length(way)))-u.model[3].xyz);
}
// In four steps for the samples of a pixel, and in a few more for the pixels beside each other.
fn arriving(s:VertexOut)->f32{
    let dither=fract(52.982*fract(dot(floor(s.clip.xy),vec2(.06711,.005838))));
    return clamp(1.25*smoothstep(climate.fog.x,climate.fog.y,2.-s.view_position.z)+.25*(dither-.5),0.,1.);
}
