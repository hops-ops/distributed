// In a portrait every hair is drawn, and the locks are the dark inside of the hair.
// Their shadow is still that of whole locks.

// The ribbons of src/hair.rs have no width until here. They run along the
// normal, and turn around it to face the eye.
fn vesper_ribbon(p:vec3<f32>,along:vec3<f32>,half:f32)->vec3<f32> {
    let m=u.view*u.model;
    let side=normalize(cross((m*vec4(along,0.)).xyz,(m*vec4(p,1.)).xyz));
    return p+half*(transpose(m)*vec4(side,0.)).xyz/dot(m[0].xyz,m[0].xyz);
}
fn deform(position:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    if u.custom[7].y<2. {return vesper_deform(position,normal,uv);}
    let kind=u.custom[7].x;
    // No need for the painted edge of the hair, nor for the cap on the scalp,
    // the bulges of curls and short tufts (fibre.mjs).
    if kind==7. || (kind==4. && uv.x>20.) {return vec3(0.);}
    let moved=position+vesper_sway(position,uv);
    // The fewer are drawn, the wider they are (`thin` in avatar.rs).
    if kind==5. {return vesper_ribbon(moved,normal,(uv.x+.01)*(u.custom[7].y-1.));}
    let cut=u.custom[8].w;
    // A loc is seen as it is.
    if cut==12. {return moved;}
    return moved-normal*select(.0018,.012,cut==7. || cut==9.);
}
