// Adapt to the shadow below overburden even at midday. Light falls
// off from the eye, leaving distant chambers and exits distinct. Catch
// the rough faces of steps, including rock just above a low ceiling.
fn cut_light(s:VertexOut,input:LitSurface,depth:f32)->LitSurface {
    if depth<=0. {return input;}
    let night=1.-smoothstep(.06,.44,climate.sun.w);
    let shelter=smoothstep(.025,.83,-s.uv2.y-1.);
    let deep=smoothstep(2.2,6.4,depth);
    let shade=max(shelter,.75*deep);
    if max(night,shade)<=0. {return input;}
    let d2=dot(s.view_position,s.view_position);
    let near=(1.-smoothstep(24.,100.,d2))/(1.+.051*d2);
    let face=max(0.,dot(input.normal,normalize(-s.view_position)));
    let bounce=vec3f(.09,.14,.23)+near*(.3+.7*face)*vec3f(.88,.80,.70);
    let ambient=vec3f(.065,.092,.14)+near*(.4+.6*face)*vec3f(.38,.36,.32);
    let irradiance=mix(night*ambient,bounce,shade);
    var result=input;
    result.emissive+=fragment_diffuse.rgb*irradiance*smoothstep(.005,.16,depth);
    return result;
}
