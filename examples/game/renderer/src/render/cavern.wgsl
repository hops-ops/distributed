// The light in a room by day: what comes in at its windows and door goes from
// wall to wall, and little of it gets into the corners. The eye is used to it.
fn room_light(p:vec3<f32>,n:vec3<f32>)->f32 {
    let ground=climate.house[0]; let roof=climate.house[1];
    let lo=vec3(ground.x,roof.z,ground.y); let hi=vec3(ground.z,roof.x,ground.w);
    let low=exp(-3.*max(p-lo,vec3(0.)))*(1.-n);
    let high=exp(-3.*max(hi-p,vec3(0.)))*(1.+n);
    let open=(1.-.30*low)*(1.-.30*high);
    return open.x*open.y*open.z*(1.5+.18*n.y);
}
// Takes the light of the sky back out of a surface that lies underground, and
// some of it under the crowns of an old wood. In a house the light of the room
// takes its place. The lamps still reach it, and the sun is up to the shadow of
// the roof or the leaves.
fn without_sky(s:VertexOut,input:LitSurface,keep:f32)->LitSurface {
    var result=input;
    let cave=underground(s.position);
    let house=indoors(s.position);
    let deep=max(cave,.30*wooded(s.position));
    if max(deep,house)<=0. {return result;}
    let n=transpose(mat3x3(u.view[0].xyz,u.view[1].xyz,u.view[2].xyz))*result.normal;
    var sky=u.ambient.xyz; var room=sky;
    for(var i=0u;i<light_count();i++) {
        if light_type(i)==3. {
            sky+=mix(u.light_params[i].xyz,u.light_color[i].xyz,n.y*.5+.5);
            room+=mix(u.light_params[i].xyz,u.light_color[i].xyz,.6);
        }
    }
    let color=fragment_diffuse.rgb*(1.-result.metalness)*.31830989;
    if house>0. {
        if climate.house[1].w<0. {
            // Shop lanterns light the aisle after sunset.
            let center=(climate.house[0].xy+climate.house[0].zw)*.5;
            let offset=s.position.xz-center;
            result.emissive+=house*fragment_diffuse.rgb*vec3(.72,.39,.19)*(.32+.68*exp(-.068*dot(offset,offset)));
        }
        result.emissive+=house*color*(vec3(1.08,1.,.90)*room*room_light(s.position,n)-sky);
        return result;
    }
    // Light that the crystals and the lamps throw from wall to wall, or that
    // has come through leaves.
    var bounce=mix(vec3(.150,.240,.380),vec3(.230,.290,.140),climate.sun.w);
    if cave>0. {bounce=vec3(.15,.21,.29);}
    result.emissive+=deep*(fragment_diffuse.rgb*bounce-(1.-keep)*color*sky);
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
