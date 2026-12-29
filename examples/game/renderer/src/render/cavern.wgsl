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
    let size=vec3(ground.z,ground.y,ceiling())-lo;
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
    let sky=falls(p,n,0);
    // A patch of sun on boards throws warm light on. White walls take some of its color,
    // and an eye gets used to most of the rest.
    let sunny=.5*climate.solar.w*falls(p,n,1970);
    let day=mix(.62,1.85,used)*pow(sky+sunny,.65);
    let warm=vec3(1.13,1.,.84)*mix(vec3(1.),climate.solar.rgb,.35);
    let tint=mix(vec3(1.,1.,.98),warm,sunny/max(sky+sunny,1.e-4));
    var light=1.25*day/(1.+.35*day)*dull*(1.-.6*on)*tint*outside;
    if on>0. {light+=on*pow(falls(p,n,500),.8)*LAMP;}
    return light;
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
// 1 for a face in a room, which the street does not light.
var<private> roofed=0.;
// What the lamps and lit windows of a town throw on a face that looks along `n`.
fn streetlight(p:vec3<f32>,n:vec3<f32>)->vec3<f32> {
    let on=evening();
    if on<=0. {return vec3(0.);}
    var sum=vec3(0.);
    for(var i=0;i<i32(climate.lamps[0].x);i++) {
        let lamp=climate.lamps[1+2*i];
        let to=lamp.xyz-p; let far=dot(to,to);
        let side=climate.lamps[2+2*i];
        let most=select(256.,1296.,side.w<0.);
        if far>most || dot(n,to)< -.09*sqrt(far) {continue;}
        let ray=to/sqrt(far);
        let out=dot(-ray.xz,side.xy);
        // A flame shines all around as far as the wall lets it, a window ahead, and
        // a flat lamp has a hood over it.
        let size=4.*side.z*max(side.w,0.);
        var much=select(max(out,0.),smoothstep(-.12,.05,out),size<.2);
        if side.w<.1 {much=smoothstep(-.05,.45,ray.y);}
        var facing=max(.92*dot(n,ray)+.08,0.); var soft=.3+size;
        // An eye gets used to a headlamp: what is close does not blind it. A road throws
        // much of the light back where it came from, though it falls nearly along it.
        if side.w<0. {
            much=headlight(side,-ray,sqrt(far));
            facing=3.6*smoothstep(-.09,.03,dot(n,ray)); soft=150.;
        }
        let edge=1.-far/most;
        sum+=lamp_light(lamp,side)*much*edge*edge*facing/(far+soft);
    }
    // Light that has gone from wall to wall and through the wet air is everywhere.
    let stray=vec3(.034,.024,.015)*(.6+.4*n.y)*climate.lamps[0].y;
    return on*(sum*.31830989+stray);
}
// What a wet street shows of them, where the eye's ray goes off along `ray`. Each
// ripple leans a little, which draws a light out toward the eye.
fn gleam(p:vec3<f32>,ray:vec3<f32>,rough:f32)->vec3<f32> {
    let on=evening();
    if on<=0. {return vec3(0.);}
    let across=normalize(vec3(ray.z,1.e-5,-ray.x));
    var sum=vec3(0.);
    for(var i=0;i<i32(climate.lamps[0].x);i++) {
        let lamp=climate.lamps[1+2*i];
        let to=lamp.xyz-p; let far=dot(to,ray);
        let miss=to-ray*far;
        let most=2.+2.5*far*rough;
        if far<=0. || dot(miss,miss)>most*most {continue;}
        let side=climate.lamps[2+2*i];
        let x=dot(miss,across); let y=length(miss-across*x);
        let blur=far*rough*vec2(.10+.6*ray.y,1.);
        let turned=select(1.,abs(side.x*across.z-side.y*across.x),any(side.xy!=vec2(0.)));
        let half=vec2(side.z*max(turned,.1),select(side.w,side.z,side.w<0.));
        let wide=half*half+blur*blur;
        var front=smoothstep(-.12,.05,dot(-ray.xz,side.xy));
        if side.w<0. {front*=.004+headlight(side,-ray,0.);}
        sum+=lamp_light(lamp,side)*front*exp(-(x*x/wide.x+y*y/wide.y))/(3.14159265*sqrt(wide.x*wide.y));
    }
    return on*sum;
}
// The sun or the moon behind clouds has no image: what comes from there is a wide glow.
fn veiled(rough:f32)->f32 {
    let moon=(1.-climate.sun.w)*smoothstep(.52,.98,climate.air.x);
    return max(rough,.8*clamp(climate.sun.w-climate.solar.w+moon,0.,1.));
}
// How much of the sky is behind a house, for a mirror that lies on the ground.
fn behind_house(p:vec3<f32>,ray:vec3<f32>)->f32 {
    if climate.shelter.z<.5 {return 0.;}
    var hidden=0.;
    for(var far=.4;far<24.;far*=1.45) {hidden=max(hidden,sheltered(p+ray*far));}
    return hidden;
}
// Wet ground: how damp it is, and how much of it is under standing water, whose ripples
// lean by `tilt`.
fn filmed(s:VertexOut,input:LitSurface,film:vec2<f32>,tilt:vec2<f32>)->LitSurface {
    var result=input;
    result.normal=normalize(mix(input.normal,(u.view*vec4(tilt.x,1.,tilt.y,0.)).xyz,.95*film.y));
    result.roughness=mix(mix(input.roughness,min(input.roughness,.36),film.x),.07,film.y);
    let n=(transpose(u.view)*vec4(result.normal,0.)).xyz;
    let view=normalize(u.camera.xyz-s.position);
    let R=reflect(-view,n);
    let much=.02+.98*pow(1.-clamp(dot(view,n),0.,1.),5.);
    result.emissive=mix(input.emissive,much*overhead(R),.35*film.x);
    if film.y>0. {
        // An eye on dark ground sees more of a mirror than the share of light it throws back.
        let clear=mix(.13,1.,pow(1.-clamp(dot(view,n),0.,1.),2.3));
        let shown=mix(overhead(R),vec3(.045,.040,.034)*(.06+.94*climate.sun.w),behind_house(s.position,R));
        result.emissive=mix(result.emissive,clear*shown,film.y);
    }
    result.emissive+=much*mix(film.x,1.,film.y)*gleam(s.position,R,mix(.24,.05,film.y));
    return result;
}
// Takes the light of the sky back out of a surface that lies underground, and
// some of it under the crowns of an old wood. In a house the light of the room
// takes its place. The lamps still reach it, and the sun is up to the shadow of
// the roof or the leaves.
@diagnostic(off,derivative_uniformity)
fn without_sky(s:VertexOut,input:LitSurface,keep:f32)->LitSurface {
    var result=input;
    // The relief that is finer than a pixel faces many ways, and mirrors as if it were rougher:
    // without this it sparkles (Tokuyoshi and Kaplanyan 2019, as in Overclock.js,
    // https://github.com/Cookiebubba/Overclock.js, MIT).
    let along_x=dpdx(input.normal); let along_y=dpdy(input.normal);
    let ways=min(.12*(dot(along_x,along_x)+dot(along_y,along_y)),.115);
    result.roughness=pow(pow(input.roughness,4.)+ways,.25);
    // Off both maps: `transform_light_color` takes care of the shadows.
    result.shadow_position=vec3(1.e6);
    let cave=underground(s.position);
    // The top of a roof is not in the room below: what counts is the air that a
    // surface looks into.
    let n=transpose(mat3x3(u.view[0].xyz,u.view[1].xyz,u.view[2].xyz))*result.normal;
    let house=indoors(s.position+.12*n);
    let deep=max(cave,.30*wooded(s.position));
    var thrown=lamplight(s.position);
    // Indoors nobody has to ask every lamp of the town.
    if max(house,roofed)<1. {thrown+=(1.-roofed)*streetlight(s.position,n);}
    result.emissive+=(1.-house)*fragment_diffuse.rgb*thrown;
    if max(deep,house)<=0. {return result;}
    let sky=outdoors(n.y*.5+.5);
    let color=fragment_diffuse.rgb*(1.-result.metalness)*.31830989;
    if house>0. {
        dazzle*=mix(1.,2.6,house*used_to()*climate.sun.w);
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
