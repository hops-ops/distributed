// Mountains seen from far off. The ground of the rooms fades into this same
// function with distance, so a slope keeps its shape past the fog that hides
// a level plain.
fn crag_cell(i:vec2<f32>,wrap:f32)->f32{
    let q=i-wrap*floor(i/wrap);
    var a=fract(q.xyx*vec3(.1031,.1030,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
// Smooth noise over the 1280 m phase lattice, `wrap` cells to a period.
fn crag_noise(p:vec2<f32>,wrap:f32)->f32{
    let q=p*wrap/1280.;
    let i=floor(q); let f=fract(q); let h=f*f*(3.-2.*f);
    return mix(mix(crag_cell(i,wrap),crag_cell(i+vec2(1.,0.),wrap),h.x),
        mix(crag_cell(i+vec2(0.,1.),wrap),crag_cell(i+vec2(1.),wrap),h.x),h.y);
}
// Snow that lies on the summits all year, over a slope `n`.
fn summit_snow(p:vec2<f32>,rise:f32,up:f32)->f32{
    if rise<36. {return 0.;}
    let grain=.6*crag_noise(p,256.)+.4*crag_noise(p.yx,512.);
    return smoothstep(45.,53.,rise+9.*(grain-.5))*smoothstep(.70,.86,up+.14*(grain-.5));
}
// `p` is the place on the phase lattice, `rise` its height over the datum, `n`
// the ground's normal, and `ray` leads there from the eye.
// The caller brings stone.wgsl and country.wgsl.
fn vista(p:vec2<f32>,kind:vec2<f32>,rise:f32,n:vec3<f32>,ray:vec3<f32>)->vec3<f32>{
    let broad=crag_noise(p,64.);
    let grain=.6*crag_noise(p,256.)+.4*crag_noise(p.yx,512.);
    let bare=clamp(smoothstep(.93,.80,n.y+.10*(grain-.5))+smoothstep(20.,38.,rise+16.*(broad-.5)),0.,1.);
    let cured=climate.grass.y;
    let pasture=mix(mix(vec3(.150,.178,.078),vec3(.225,.232,.104),grain),vec3(.36,.29,.13),.75*cured);
    let wood=mix(vec3(.040,.085,.052),vec3(.062,.112,.058),grain);
    let grown=mix(pasture,wood,smoothstep(.46,.62,broad));
    let rock=stone_bed(vec3(p.x-20.,rise,p.y-20.),kind,1.-smoothstep(.25,.65,n.y)).rgb*(.72+.5*grain);
    let cover=max(summit_snow(p,rise,n.y),clamp(climate.ground.x*1.4,0.,1.)*smoothstep(.70,.86,n.y+.14*(grain-.5)));
    let base=mix(mix(grown,rock,bare),vec3(.80,.86,.93),cover);
    let face=normalize(n+vec3(grain-.5,0.,broad-.5)*.5*bare);
    let seen=distant(base,face,rise+3.*(broad-.5),ray);
    if seen.a<=0. {return seen.rgb;}
    return mix(seen.rgb,country(ray,length(ray)),seen.a);
}
