// Takes the light of the sky back out of a surface that lies underground, and
// most of it under the crowns of an old wood or in a house. The lamps still
// reach it, and the sun is up to the shadow of the roof or the leaves.
fn without_sky(s:VertexOut,input:LitSurface,keep:f32)->LitSurface {
    var result=input;
    let cave=underground(s.position);
    let house=.42*indoors(s.position);
    let deep=max(cave,max(house,.30*wooded(s.position)));
    if deep<=0. {return result;}
    var sky=u.ambient.xyz;
    for(var i=0u;i<light_count();i++) {
        if light_type(i)==3. {
            let up=(u.view*vec4(0.,1.,0.,0.)).xyz;
            sky+=mix(u.light_params[i].xyz,u.light_color[i].xyz,dot(result.normal,up)*.5+.5);
        }
    }
    // Light that the crystals and the lamps throw from wall to wall, or that
    // has come through leaves, a door or a window.
    var bounce=mix(vec3(.150,.240,.380),vec3(.230,.290,.140),climate.sun.w);
    if house>0. {bounce=mix(vec3(.060,.075,.110),vec3(.230,.195,.150),climate.sun.w);}
    if house>0. && climate.house[1].w>.5 {
        let center=(climate.house[0].xy+climate.house[0].zw)*.5;
        let offset=s.position.xz-center;
        bounce+=vec3(.72,.39,.19)*(.32+.68*exp(-.068*dot(offset,offset)));
    }
    if cave>0. {bounce=vec3(.15,.21,.29);}
    result.emissive+=deep*fragment_diffuse.rgb*(bounce-(1.-keep)*(1.-result.metalness)*sky*.31830989);
    return result;
}
// The haze has been mixed in by depth, as bright as the sky. The air of a cave
// is dark.
fn cave_air(c:vec4<f32>)->vec4<f32> {
    if climate.caves[0].z>1.5 {return c;} // the haze of the temple is its own
    let s=fragment_surface;
    let fog=smoothstep(u.fog_params.y,u.fog_params.z,-s.view_position.z);
    if fog<=0. {return c;}
    return vec4(c.rgb-.94*fog*underground(s.position)*u.fog_color.rgb,c.a);
}
