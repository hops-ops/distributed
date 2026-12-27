// The light on a face in a house by day: what comes in at its windows and holes,
// and goes from wall to wall (masonry::daylight::falls). An eye in there is used to
// it, and sees more in the corners than a picture would. From outside it is dark.
fn room_light(p:vec3<f32>,n:vec3<f32>)->f32 {
    let ground=climate.house[0]; let roof=climate.house[1];
    let lo=vec3(ground.x,ground.w,roof.z);
    let size=vec3(ground.z,ground.y,roof.x)-lo;
    let most=vec3(10.,10.,5.);
    let q=clamp((p.xzy-lo)/size*most-.5,vec3(0.),most-1.001);
    let i=vec3<i32>(q); let f=q-vec3<f32>(i);
    var light=vec4(0.);
    for(var k=0;k<8;k++) {
        let c=vec3(k&1,(k>>1u)&1,k>>2u);
        let w=select(1.-f,f,c==vec3(1));
        let at=i+c;
        light+=w.x*w.y*w.z*climate.daylight[at.x+10*(at.y+10*at.z)];
    }
    let long=length(light.yzw);
    let toward=dot(light.yzw,vec3(n.x,-n.z,n.y))/max(long,1.e-6);
    let one=min(long/max(light.x,1.e-6),1.);
    let even=(1.-one)/(1.+one);
    let sharp=1.+2.*one;
    let lobe=(sharp+1.)*pow(max(.5+.5*toward,0.),sharp);
    let eye=-(vec4(u.view[3].xyz,0.)*u.view).xyz;
    let hero=vec3(climate.wonder.z,roof.x-1.,climate.wonder.w);
    let used=max(indoors(eye),indoors(hero));
    return mix(.62,1.45,used)*pow(light.x*(even+(1.-even)*lobe),.62);
}
// Takes the light of the sky back out of a surface that lies underground, and
// some of it under the crowns of an old wood. In a house the light of the room
// takes its place. The lamps still reach it, and the sun is up to the shadow of
// the roof or the leaves.
fn without_sky(s:VertexOut,input:LitSurface,keep:f32)->LitSurface {
    var result=input;
    let cave=underground(s.position);
    // The top of a roof is not in the room below: what counts is the air that a
    // surface looks into.
    let n=transpose(mat3x3(u.view[0].xyz,u.view[1].xyz,u.view[2].xyz))*result.normal;
    let house=indoors(s.position+.12*n);
    let deep=max(cave,.30*wooded(s.position));
    if max(deep,house)<=0. {return result;}
    var sky=u.ambient.xyz; var room=sky;
    for(var i=0u;i<light_count();i++) {
        if light_type(i)==3. {
            sky+=mix(u.light_params[i].xyz,u.light_color[i].xyz,n.y*.5+.5);
            room+=mix(u.light_params[i].xyz,u.light_color[i].xyz,.6);
        }
    }
    let color=fragment_diffuse.rgb*(1.-result.metalness)*.31830989;
    if house>0. {
        result.emissive+=house*color*(vec3(1.03,1.,.94)*room*room_light(s.position,n)-sky);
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
