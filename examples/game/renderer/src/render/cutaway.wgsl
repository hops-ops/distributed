// Whether a creature opens up here, because it stands between the orbit camera
// and its subject. Its shadow, its warnings and the actors in front of the player
// stay.
fn in_the_way(s:VertexOut)->bool{
    if u.custom[3].w>=-.5 {return false;}
    let height=u.custom[0].w;
    let radius=-.5*u.custom[3].w*length(u.model[0].xyz);
    let low=(u.view*u.model*vec4(0.,height*.21,0.,1.)).xyz;
    let high=(u.view*u.model*vec4(0.,height*.92,0.,1.)).xyz;
    let axis=high-low;
    let along=clamp(-dot(low,axis)/max(dot(axis,axis),.0001),0.,1.);
    let clearance=length(low+axis*along);
    let eye=smoothstep(radius*.88,radius+.62,clearance);
    let close=smoothstep(.19,.68,length(s.view_position));
    let between=smoothstep(1.15,2.9,climate.edge.z+s.view_position.z);
    let central=1.-smoothstep(.46,1.14,length(s.view_position.xy));
    let coverage=min(min(eye,close),1.-.77*between*central);
    let pattern=fract(52.9829189*fract(dot(floor(s.clip.xy),vec2(.06711056,.00583715))));
    return coverage<=pattern;
}
