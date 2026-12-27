// How much of the light on the way between two places in a room is that of the
// second one. If a wall stands between them, it is all of the one on this side.
fn past(at:f32,wall:i32)->f32 {
    let stands=climate.light[1720+wall/4][wall%4];
    return select(at,step(stands,at),stands<=1.);
}
// How much light falls on a face in a house (masonry::daylight::falls), from the
// day or, further on in the list, from its lamps.
fn falls(p:vec3<f32>,n:vec3<f32>,first:i32)->f32 {
    let ground=climate.house[0]; let roof=climate.house[1];
    let lo=vec3(ground.x,ground.w,roof.z);
    let size=vec3(ground.z,ground.y,roof.x)-lo;
    let most=vec3(10.,10.,5.);
    // Of the air before it, so that it is on the right side of its wall.
    let q=clamp((p.xzy+.12*n.xzy-lo)/size*most-.5,vec3(0.),most-1.001);
    let i=vec3<i32>(q); let f=q-vec3<f32>(i);
    var light=vec4(0.);
    for(var k=0;k<2;k++) {
        let at=i.x+10*(i.y+10*(i.z+k));
        let here=first+at;
        let east=past(f.x,at);
        let north=mix(past(f.y,500+at),past(f.y,501+at),east);
        let a=mix(climate.light[here],climate.light[here+1],east);
        let b=mix(climate.light[here+10],climate.light[here+11],past(f.x,at+10));
        light+=select(1.-f.z,f.z,k==1)*mix(a,b,north);
    }
    let long=length(light.yzw);
    let toward=dot(light.yzw,vec3(n.x,-n.z,n.y))/max(long,1.e-6);
    let one=min(long/max(light.x,1.e-6),1.);
    let even=(1.-one)/(1.+one);
    let sharp=1.+2.*one;
    return light.x*(even+(1.-even)*(sharp+1.)*pow(max(.5+.5*toward,0.),sharp));
}
// How far the eye is used to the light in the house.
fn used_to()->f32 {
    let eye=-(vec4(u.view[3].xyz,0.)*u.view).xyz;
    let hero=vec3(climate.wonder.z,climate.house[1].x-1.,climate.wonder.w);
    return max(indoors(eye),indoors(hero));
}
// How much brighter the sun is on a surface to an eye that is used to a room.
var<private> dazzle:f32=1.;
// All light in a house, from this much outside. An eye in there is used to it, and
// sees more in the corners than a picture would. From outside it is dark by day,
// and where lamps are on the night is darker than it was.
fn room_light(p:vec3<f32>,n:vec3<f32>,outside:vec3<f32>)->vec3<f32> {
    let used=used_to();
    let on=evening();
    // Clouds spread the light of the sun over the ground outside. Less of that comes
    // in, and least of all from under a storm.
    let dull=(1.-.25*climate.air.x)*(1.-mix(.6,.3,used)*climate.air.z);
    // Right at a door it is not that much brighter, or a picture would burn out there.
    let day=mix(.62,1.85,used)*pow(falls(p,n,0),.65);
    var light=1.25*day/(1.+.35*day)*dull*(1.-.6*on)*vec3(1.03,1.,.95)*outside;
    if on>0. {light+=on*pow(falls(p,n,500),.8)*LAMP;}
    return light;
}
// All light in a shop of the city. By day what comes in at its front goes from wall
// to wall, and little of it gets into the corners. Lanterns light the aisle.
fn aisle(p:vec3<f32>,n:vec3<f32>,outside:vec3<f32>)->vec3<f32> {
    let ground=climate.house[0]; let roof=climate.house[1];
    let lo=vec3(ground.x,roof.z,ground.y); let hi=vec3(ground.z,roof.x,ground.w);
    let low=exp(-3.*max(p-lo,vec3(0.)))*(1.-n);
    let high=exp(-3.*max(hi-p,vec3(0.)))*(1.+n);
    let open=(1.-.30*low)*(1.-.30*high);
    let day=open.x*open.y*open.z*(1.5+.18*n.y);
    let far=p.xz-.5*(ground.xy+ground.zw);
    return vec3(1.08,1.,.90)*day*outside+vec3(2.26,1.22,.60)*(.32+.68*exp(-.068*dot(far,far)));
}
// What the sky and the ground outside throw on a face, all of the sky if it looks
// straight up (1).
fn outdoors(up:f32)->vec3<f32> {
    var light=u.ambient.xyz;
    for(var i=0u;i<light_count();i++) {
        if light_type(i)==3. {light+=mix(u.light_params[i].xyz,u.light_color[i].xyz,up);}
    }
    return light;
}
// No light of a lamp gets through the walls of a house: how much of it stays for
// what is this far in the house.
fn screened(i:u32,inside:f32)->f32 {
    if light_type(i)!=1. {return 1.;}
    return 1.-abs(inside-indoors(u.light_position[i].xyz));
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
    result.emissive+=(1.-house)*fragment_diffuse.rgb*lamplight(s.position);
    if max(deep,house)<=0. {return result;}
    let sky=outdoors(n.y*.5+.5);
    let color=fragment_diffuse.rgb*(1.-result.metalness)*.31830989;
    if house>0. {
        if climate.house[1].w<0. {
            result.emissive+=house*color*(aisle(s.position,n,outdoors(.6))-sky);
            return result;
        }
        dazzle=mix(1.,2.6,house*used_to()*climate.sun.w);
        result.emissive+=house*color*(room_light(s.position,n,outdoors(.6))-sky);
        return result;
    }
    // Light that the crystals and the lamps throw from wall to wall, or that
    // has come through leaves.
    var bounce=mix(vec3(.150,.240,.380),vec3(.230,.290,.140),climate.sun.w);
    if cave>0. {bounce=vec3(.15,.21,.29);}
    result.emissive+=deep*(fragment_diffuse.rgb*bounce-(1.-keep)*color*sky);
    return result;
}
// The haze has been mixed in by depth, in one colour. It is brighter toward a
// low sun, and the air of a cave is dark.
fn cave_air(c:vec4<f32>)->vec4<f32> {
    if climate.caves[0].z>1.5 {return c;} // the haze of the temple is its own
    let s=fragment_surface;
    let fog=smoothstep(u.fog_params.y,u.fog_params.z,-s.view_position.z);
    if fog<=0. {return c;}
    let air=far_land(s.position-u.camera.xyz)*(1.-.94*underground(s.position));
    return vec4(c.rgb+fog*(air-u.fog_color.rgb),c.a);
}
