// A portrait has every hair, and not the locks that stand for them in the pit.

// The ribbons of src/hair.rs have no width until here. They run along the
// normal, and turn around it to face the eye, which has those coordinates in the figure
// (`Avatar::show`). One that points at the eye has no side to turn, and would be a small
// square.
fn vesper_ribbon(p:vec3<f32>,along:vec3<f32>,half:f32)->vec3<f32> {
    let eye=vec3(u.custom[0].w,u.custom[1].w,u.custom[3].y);
    let side=cross(normalize(along),normalize(p-eye));
    let slant=length(side);
    return p+half*smoothstep(0.,.35,slant)/max(slant,1.e-6)*side;
}
// Where the picture and the temporal motion of a portrait have a vertex. `skin` is how far
// the skin under a hair of a beard has moved.
fn vesper_grown(position:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>,skin:vec3<f32>)->vec3<f32> {
    if u.custom[7].y<2. {return vesper_deform(position,normal,uv);}
    let kind=u.custom[7].x;
    // No need for the painted edge of the hair, nor for the cap on the scalp under locs
    // (fibre.mjs).
    if kind==7. || (kind==4. && uv.x>20.) {return vec3(0.);}
    var moved=position+skin;
    // A hair of a beard does not sway. It has its number there.
    if uv.y>=0. {moved+=vesper_sway(position,uv);}
    // The fewer are drawn, the wider they are (`Avatar::show`). But one with a single hair is
    // seen alone, and would be a stroke of a pen. And what is inside a flat lock would come out
    // at its sides (`FLAT` in src/hair.rs).
    let flat=uv.x< -.5;
    let half=uv.x+select(.01,1.,flat);
    let fewer=u.custom[7].y-1.;
    let wider=mix(1.,fewer,select(smoothstep(.0002,.0006,abs(half)),.25,flat));
    if kind==5. {return vesper_ribbon(moved,normal,half*wider);}
    return moved;
}
