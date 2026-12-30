// A single analytic tuft and leaf per sample for the software renderer.
// Keep the same spray coordinates in the colour and shadow passes. The
// central stem, side shoots and leaflets meet along the same angled lines.
fn spray(uv:vec2f,_fine:f32)->Twig {
    let number=floor(uv.x*.125+.5);
    let kind=plant_kind(uv);
    let key=number%64.;
    let fern=kind==FERN;
    let conifer=kind==6 || kind==7;
    let scale=select(1.,FROND,fern);
    let x=(uv.x-8.*number)*scale;
    let r=abs(x);
    let t=uv.y*select(.3125,1.,fern);
    let taper=clamp((1.-t)*(t+.32)*2.35,0.,1.);
    let reach=select(select(1.16*taper,1.05*(1.-t*t),conifer),.21*taper,fern);
    let slope=select(.41,.67,conifer);
    let spacing=select(.32,.064,fern);
    let row=(uv.y-r*slope)/spacing+.5*step(0.,x);
    let shoot=leaf_hash(vec2f(floor(row),key+step(0.,x)*65.));
    let edge=reach*(.72+.28*shoot)-r;
    let h=abs(fract(row)-.5)*spacing;
    let stem=select(.032,.007,fern)*(1.-t)-r;
    let branch=min(min(.012*(1.-t)+.004-h,edge),uv.y-r*slope);
    let wood=max(stem,branch);
    if bare(kind) {
        return Twig(select(wood,-1.,leaf_hash(vec2f(key,3.))<.4),1.,.5,0.);
    }
    if fern {
        let pinna=min(min(edge,.026*(1.-.7*r/max(.001,reach))-h),uv.y-.1);
        return Twig(max(stem,pinna),0.,.35+.46*shoot,shoot);
    }
    // Stagger the leaf pairs along each shoot. Use only chart coordinates
    // so the cutout stays fixed as the camera moves and in the shadow map.
    let cell=select(.123,.096,conifer)*(.86+.25*fract(key*.613));
    let along=x/cell;
    let across=(uv.y-r*slope)/cell+along*(.26-.74*fract(key*.419)+.19*x);
    let tile=vec2f(along+fract(floor(across)*.618+key*.735)-.29*across,across);
    let seed=leaf_hash(floor(tile)+vec2f(key,0.));
    let shift=vec2f(fract(seed*31.),fract(seed*13.))-.5;
    let p=fract(tile)-.5-.38*shift;
    let q=vec2f(p.x+p.y*(seed-.5)*1.6,p.y*select(.74,.49,conifer));
    let tip=(.52-.17*seed-length(q)-.27*abs(q.y))*cell;
    let fill=min(min(tip,edge),(.34+.25*seed)*spacing-h);
    let blade=select(fill,-cell,seed<.09);
    return Twig(max(wood,blade),step(blade,wood),.17+.62*seed+.18*shoot,seed);
}
