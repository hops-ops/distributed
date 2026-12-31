// A portrait has every hair, and not the locks that stand for them in the pit.

// The ribbons of src/hair.rs have no width until here. They run along the
// normal, and turn around it to face the eye. One that points at the eye has no side to
// turn, and would be a small square.
fn vesper_ribbon(p:vec3<f32>,along:vec3<f32>,half:f32)->vec3<f32> {
    let m=u.view*u.model;
    let side=cross(normalize((m*vec4(along,0.)).xyz),normalize((m*vec4(p,1.)).xyz));
    let slant=length(side);
    let wide=half*smoothstep(0.,.35,slant)/max(slant,1.e-6);
    return p+wide*(transpose(m)*vec4(side,0.)).xyz/dot(m[0].xyz,m[0].xyz);
}
fn deform(position:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    if u.custom[7].y<2. {return vesper_deform(position,normal,uv);}
    let kind=u.custom[7].x;
    // No need for the painted edge of the hair, nor for the cap on the scalp under locs
    // (fibre.mjs).
    if kind==7. || (kind==4. && uv.x>20.) {return vec3(0.);}
    var moved=position;
    // A hair of a beard does not sway. It has its number there, and goes with the skin,
    // which moves before the joints do.
    if uv.y<0. {
        moved+=skin_morph(tsl_vertex_index,vec3(0.),whisker(u32(-uv.y)-1u),vec4(0.),vec4(0.)).normal;
    } else {
        moved+=vesper_sway(position,uv);
    }
    // The fewer are drawn, the wider they are (`thin` in avatar.rs). But one with a single
    // hair is seen alone, and would be a stroke of a pen.
    let half=uv.x+.01;
    let wider=mix(1.,u.custom[7].y-1.,smoothstep(.0002,.0006,abs(half)));
    if kind==5. {return vesper_ribbon(moved,normal,half*wider);}
    return moved;
}
