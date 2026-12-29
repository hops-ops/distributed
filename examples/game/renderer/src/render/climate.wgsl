// Matches Environment::advance. All landscape passes use the same snapshot.
const PRINTS=128;
struct Climate {
    field: vec4<f32>, // time, wind, rain, daylight
    heat: vec4<f32>,  // snow, first three coals
    edge: vec4<f32>,  // last two coals, orbit distance, signed camera water depth
    haze: vec4<f32>,  // horizon RGB, ground moisture
    ground: vec4<f32>, // snow cover, wave phase, wave speed, water level
    sun: vec4<f32>, // direction XYZ, daylight
    moon: vec4<f32>, // direction XYZ, night
    solar: vec4<f32>, // beam tint RGB, strength
    air: vec4<f32>, // clouds, fog, storm, sunset
    wind: vec4<f32>, // horizontal wind, advected offset XZ
    strike: vec4<f32>, // direction XYZ, return stroke
    optics: vec4<f32>, // flash, rainbow, season, moonlight
    dome: vec4<f32>, // two panorama pages, interpolation, authored formation
    grass: vec4<f32>, // drying, autumn curing, winter litter, flowering
    wonder: vec4<f32>, // aurora and plankton where the hero stands, hero XZ
    gain: vec4<f32>, // exposure of the clear sky RGB, light from all of the sky
    glow: vec4<f32>, // how much brighter haze is toward the sun RGB, how much hides the clear sky
    land: vec4<f32>, // the ground far off RGB, height of the eye
    fog: vec4<f32>, // where haze begins and where it is complete, how far plants are drawn (m)
    region_stone: vec4<f32>, // normalized pigment RGB, optional material strength
    region_earth: vec4<f32>,
    region_timber: vec4<f32>,
    region_canopy: vec4<f32>,
    region_accent: vec4<f32>,
    prints: array<vec4<f32>,PRINTS>, // footprints (tracks::Tracks::uniforms), 0 after the last
    // Where a laser burnt something: XYZ, and one more than how long ago (s), the
    // latest one first, 0 after the last.
    burns: array<vec4<f32>,24>,
    // The caves nearest to the hero: middle XZ and whether there is one, then
    // the height, slopes and bend of the ledge (mobpit::cavern::Cave::plane).
    caves: array<vec4<f32>,8>,
    // The closest house: the ground that it covers inside of its walls, from and
    // to, then the height of its eaves, how much of its roof is left, the height
    // of its floor and the roof pitch. Negative marks a flat city ceiling.
    house: array<vec4<f32>,2>,
    // How much light there is at places in it and where it comes from: that of the
    // day, then that of its lamps, then how much of that falls out on 24×24 places
    // of the ground, how open 48×12 places of each wall are, where walls stand
    // between the places along x and then along y, four in each, and what patches of
    // sun throw on to the places (masonry::daylight).
    light: array<vec4<f32>,2470>,
    woods: vec4<f32>, // which of 5x5 rooms are old wood: 15 bits, then 10
    // Road contacts in camera-relative room coordinates. Counts, then
    // two vectors per vehicle and one per person, then 32 paired tyre paths
    // with a midpoint and freshness followed by the two wheel paths.
    contacts: array<vec4<f32>,145>,
    companions: array<vec4<f32>,16>, // four animals, four vectors each
    // The lamps and lit windows of a town that give the eye the most light. How many, then for each where it
    // is, how much light it sends out, which way (XZ), and half of its width and height. Beside how many
    // stands whether a town is among them (see `headlight`).
    lamps: array<vec4<f32>,81>,
    // How steeply the eye looks up to the land behind what fades, 64 ways around
    // from +X toward -Z (Land::rims).
    rims: array<vec4<f32>,16>,
    // The rooms as far as one sees (country.rs): that of the hero in the 32×32
    // after which noise repeats, then 33×33 around it, from the southwest on.
    rooms: array<vec4<u32>,274>,
    // How much of itself each of the 5×5 rooms around the hero shows, from the southwest
    // on. What it does not is seen as from afar.
    present: array<vec4<f32>,7>,
    deposits: vec4<f32>, // live clock, fraction between the two samples
    weather_pages: array<vec4<u32>,111>, // 21×21 packed snow/wetness pairs
    shelter: vec4<f32>, // where the map of that house's roofs begins, whether there is one
    roofs: array<vec4<u32>,256>, // 64×64 heights, half a metre apart (rain::Shelter)
    overcast: vec4<f32>, // where the next two maps begin XZ
    beholder: vec4<f32>, // the eye XZ
    // How much of the sun the clouds take at 64×64 places 5 m apart, and at as many
    // 40 m apart (overcast.wgsl).
    shades: array<vec4<u32>,512>,
};
@group(1) @binding(0) var<uniform> climate: Climate;

fn shade_of_clouds(k:u32)->f32 {
    return f32((climate.shades[k/16u][k/4u%4u]>>(8u*(k%4u)))&255u)/255.;
}
// Out of the map that begins with `k`, none beside it.
fn shade_at(p:vec2<f32>,k:u32)->f32 {
    if any(p<vec2(0.)) || any(p>=vec2(63.)) {return 0.;}
    let i=vec2<u32>(p); let f=fract(p);
    let j=k+64u*i.y+i.x;
    return mix(mix(shade_of_clouds(j),shade_of_clouds(j+1u),f.x),
        mix(shade_of_clouds(j+64u),shade_of_clouds(j+65u),f.x),f.y);
}
// How much of the sun the clouds leave to a place.
fn below_clouds(at:vec3<f32>)->f32 {
    let p=(at.xz-climate.overcast.xy)/5.;
    let out=abs(p-31.5);
    let wide=smoothstep(22.,31.,max(out.x,out.y));
    var shade=0.;
    if wide<1. {shade=(1.-wide)*shade_at(p,0u);}
    if wide>0. {shade+=wide*shade_at((at.xz-climate.overcast.zw)/40.,4096u);}
    return 1.-shade;
}
// The same for a place as far away as `way` is long.
fn far_below_clouds(way:vec3<f32>)->f32 {
    return below_clouds(vec3(climate.beholder.x,0.,climate.beholder.y)+way);
}

// The air is brighter on the side of a low sun.
fn sunward(ray:vec3<f32>)->vec3<f32> {
    let sun=climate.sun.xz;
    let k=.5+.5*dot(ray.xz,sun)/max(length(ray.xz)*length(sun),1.e-5);
    return climate.glow.rgb*(k*k*k-.3);
}
// The sky, grey under clouds and in fog, without its details. Clouds that rain are darker than
// the haze below them.
fn heaven(ray:vec3<f32>)->vec3<f32> {
    let clear=(1.-smoothstep(.35,.85,climate.air.x))*(1.-climate.glow.w);
    let high=mix(climate.haze.rgb,vec3(.20,.34,.62)*(.06+.94*climate.sun.w),clear);
    let wet=max(max(climate.field.z,climate.air.z),.6*climate.heat.x);
    return mix(climate.haze.rgb,high,smoothstep(0.,.6,ray.y))*(1.-.42*wet*smoothstep(.02,.25,ray.y));
}
// What a mirror shows that way: the sky, or the ground far off.
fn overhead(ray:vec3<f32>)->vec3<f32> {
    return mix(vec3(.10,.11,.06)*(.06+.94*climate.sun.w),heaven(ray),smoothstep(-.05,.10,ray.y));
}
fn hazy(ray:vec3<f32>)->vec3<f32> {return climate.haze.rgb+sunward(ray);}
// How much the weather adds to the clear air, for each kilometre.
fn murk()->f32 {return climate.air.y*climate.air.y*4.+climate.field.z*.5+climate.heat.x*.8+climate.air.z*.2;}
fn sky_rand(p:vec2<f32>)->f32 {
    var a=fract(p.xyx*vec3(.1031,.1030,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
fn sky_noise(p:vec2<f32>)->f32 {
    let i=floor(p); let f=fract(p); let h=f*f*(3.-2.*f);
    return mix(mix(sky_rand(i),sky_rand(i+vec2(1.,0.)),h.x),
               mix(sky_rand(i+vec2(0.,1.)),sky_rand(i+vec2(1.)),h.x),h.y);
}
// How much of what is so far off is lost in the air. Fog lies on the ground, and
// what stands `rise` high in the distance is seen mostly over it.
fn lost(away:f32,rise:f32)->f32 {
    let wet=clamp(climate.field.z*1.3+climate.air.z+climate.heat.x,0.,1.);
    return 1.-exp(-away*(.0007+.0075*wet+.07*climate.air.y*climate.air.y*min(1.,9./max(rise,1.))));
}
// Ground that looks along `face`, under the sky, the sun and the moon, and in the
// light that the meadows before it throw back. It is as far away as `way` is long.
fn daylit(base:vec3<f32>,face:vec3<f32>,way:vec3<f32>)->vec3<f32> {
    let beam=1.55*mix(vec3(1.,.95,.84),vec3(1.,.55,.30),climate.air.w)*climate.solar.w*far_below_clouds(way);
    let sky=mix(vec3(.62,.76,.98),vec3(.10,.15,.27),climate.moon.w)*(.42+.30*face.y);
    let meadow=vec3(.11,.13,.08)*(1.-face.y)*max(0.,climate.sun.y);
    return base*(sky+beam*(max(0.,dot(face,climate.sun.xyz))+meadow)
        +vec3(.24,.33,.52)*climate.optics.w*max(0.,dot(face,climate.moon.xyz)));
}
// The meadows of the season, or the snow on them.
fn grown()->vec3<f32> {
    return mix(mix(vec3(.195,.210,.094),vec3(.34,.27,.12),.75*climate.grass.y),
        vec3(.80,.86,.93),clamp(climate.ground.x*1.4,0.,1.));
}
const COUNTRY=33;
fn country_room(i:vec2<i32>)->u32 {
    if any(i<vec2(0)) || any(i>=vec2(COUNTRY)) {return 3u<<16u;}
    let k=u32(i.x+COUNTRY*i.y);
    return climate.rooms[1u+k/4u][k%4u];
}
// Whether one of the 4×4 parts of a room is under water.
fn country_pool(c:vec2<i32>)->f32 {
    let k=u32((c.x&3)+4*(c.y&3));
    return f32((country_room(c>>vec2(2u))>>k)&1u);
}
// How much of the water at a place is that of the sea.
fn country_sea(q:vec2<f32>)->f32 {
    let c=q-.5; let i=vec2<i32>(floor(c)); let k=smoothstep(vec2(0.),vec2(1.),fract(c));
    let at=vec4(f32((country_room(i)>>19u)&1u),f32((country_room(i+vec2(1,0))>>19u)&1u),
        f32((country_room(i+vec2(0,1))>>19u)&1u),f32((country_room(i+vec2(1))>>19u)&1u));
    return mix(mix(at.x,at.y,k.x),mix(at.z,at.w,k.x),k.y);
}
// Noise that repeats after 32 rooms, with `n` cells in them.
fn country_noise(at:vec2<f32>,n:f32)->f32 {
    let p=at*n; let i=floor(p); let f=p-i; let h=f*f*(3.-2.*f);
    let a=i-n*floor(i/n); let b=(i+1.)-n*floor((i+1.)/n);
    return mix(mix(sky_rand(a),sky_rand(vec2(b.x,a.y)),h.x),
               mix(sky_rand(vec2(a.x,b.y)),sky_rand(b),h.x),h.y);
}
// What grows in a room of the map, and in A how wild it is.
fn country_soil(room:u32)->vec4<f32> {
    let biome=(room>>16u)&3u;
    var soil=vec4(.204,.235,.088,0.);
    if biome==0u {soil=vec4(.215,.205,.120,.6);}
    if biome==1u {soil=vec4(.265,.203,.111,.3);}
    if biome==2u {soil=vec4(.140,.165,.070,1.);}
    if (room&(1u<<18u))!=0u {soil=vec4(.085,.095,.045,1.);}
    if (room&(1u<<20u))!=0u {soil=vec4(.210,.205,.195,0.);}
    return soil;
}
// Whether a path leads there, from a gate to the middle of a room where somebody
// settled. Each bends its own way.
fn country_path(q:vec2<f32>,wide:f32)->f32 {
    let i=vec2<i32>(floor(q));
    let room=country_room(i);
    if ((room>>18u)&15u)!=0u {return 0.;}
    let p=(fract(q)-.5)*40.;
    let own=vec2<f32>((climate.rooms[0].xy+vec2<u32>(i))%32u);
    var off=9.;
    for(var k=0;k<2;k++) {
        let side=f32(k)*2.+step(0.,p[k]);
        let roll=sky_rand(own+37.*(side+1.));
        if roll>.80 {continue;}
        let bend=7.*(fract(roll*17.)-.5)*sin(3.14159*min(1.,abs(p[k])/20.));
        off=min(off,abs(p[1-k]-bend)/(1.+.02*abs(bend)));
    }
    let edge=.3+.7*wide;
    return 1.-smoothstep(.95-edge,.95+edge,off);
}
// As in city.wgsl: two roads cross in a room, with pavement in between.
fn country_street(q:vec2<f32>,at:vec2<f32>,wide:f32)->vec3<f32> {
    let p=abs(fract(q)-.5)*40.;
    let lane=min(p.x,p.y); let along=max(p.x,p.y);
    let out=length(max(vec2(4.06)-p,vec2(0.)))-1.;
    let soft=.05+.6*wide;
    let worn=.86+.28*country_noise(at,2048.);
    let flags=vec3(.440,.425,.385)*worn;
    var tar=vec3(.185,.185,.182)*worn;
    tar=mix(tar,vec3(.58,.56,.49),.5*(1.-smoothstep(.79-.5*soft,.79+.5*soft,abs(along-4.72)))*(1.-smoothstep(2.68-soft,2.68+soft,lane)));
    return mix(flags,tar,smoothstep(-soft,soft,out));
}
// Level ground, so far away.
fn plain(ray:vec3<f32>,away:f32)->vec3<f32> {
    let end=climate.land.rgb+mix(.08,.3,climate.sun.w)*sunward(ray);
    let way=normalize(ray);
    let up=vec3(0.,1.,0.);
    let level=max(length(way.xz),.0001);
    let eye=vec2(climate.beholder.x,-climate.beholder.y)/40.+16.5;
    let toward=vec2(way.x,-way.z)/level;
    let q=eye+toward*away*level/40.;
    let gone=lost(away,0.);
    if gone>.995 {return end;}
    // Past the map nothing is known of it.
    let rim=max(abs(q.x-16.5),abs(q.y-16.5));
    if rim>16.5 {return mix(daylit(grown(),up,away*way),end,gone);}
    // Of a pixel's size on the ground, along the view.
    let wide=away*.0011/max(-way.y,.02);
    let at=(vec2<f32>(climate.rooms[0].xy)+q-16.5)/32.;
    let rough=vec2(country_noise(at,128.),country_noise(at+.5,128.))-.5;
    // Patches, tufts and what is too small to be told apart, until pixels are wider.
    let broad=country_noise(at,224.)-.5;
    var patchy=0.;
    var tufts=0.;
    if wide<12. {patchy=(country_noise(at,832.)-.5)*exp(-.25*wide);}
    if wide<3. {tufts=(country_noise(at,3072.)-.5)*exp(-1.1*wide);}

    // What grows there. It changes within a few metres of the edge of a room.
    let c=q-.5+.10*rough; let i=vec2<i32>(floor(c)); let k=smoothstep(vec2(.42),vec2(.58),fract(c));
    var soil=country_soil(country_room(i+vec2<i32>(k)));
    if any(k*(1.-k)>vec2(0.)) {
        soil=mix(mix(country_soil(country_room(i)),country_soil(country_room(i+vec2(1,0))),k.x),
            mix(country_soil(country_room(i+vec2(0,1))),country_soil(country_room(i+vec2(1))),k.x),k.y);
    }
    var base=mix(soil.rgb,vec3(.34,.27,.12),.75*climate.grass.y*(1.-.5*soil.a));
    // Between the plants the earth shows.
    let earth=smoothstep(.10,.42,.8*broad+.9*patchy+.5*tufts);
    base=mix(base,vec3(.205,.150,.090),(.30+.35*soil.a)*earth)*(1.+.35*broad+.45*patchy+.75*tufts);
    let path=country_path(q,wide);
    if path>0. {base=mix(base,vec3(.290,.268,.210)*(.80+.45*country_noise(at,2048.)),.8*path);}
    if (country_room(vec2<i32>(floor(q)))&(1u<<20u))!=0u {base=country_street(q,at,wide);}
    base=mix(base,vec3(.80,.86,.93),clamp(climate.ground.x*1.4,0.,1.));
    var lit=daylit(base,up,away*way);

    // Rivers, ponds and the sea.
    let w=4.*q-.5+.9*rough; let j=vec2<i32>(floor(w)); let m=smoothstep(vec2(0.),vec2(1.),fract(w));
    let wet=mix(mix(country_pool(j),country_pool(j+vec2(1,0)),m.x),
        mix(country_pool(j+vec2(0,1)),country_pool(j+vec2(1)),m.x),m.y);
    if wet>0. {
        let soft=.06+.05*wide;
        // The waves of the sea turn their faces to the eye, which looks deeper into it,
        // and higher up into the sky, than in still water.
        let sea=country_sea(q);
        let steep=min(1.,.17*sea-way.y);
        let mirror=heaven(vec3(way.x,steep,way.z))+sunward(ray);
        let clear=mix(.03,1.,pow(1.-steep,5.));
        let blue=vec3(.032,.325,.465)*mix(.13,.92,climate.field.w)*(1.-.26*climate.air.x)*(1.+.25*broad+.35*patchy);
        let water=mix(mix(daylit(vec3(.050,.085,.080),up,away*way),blue,sea),mirror,clear);
        lit=mix(lit,daylit(base*vec3(.62,.60,.60),up,away*way),smoothstep(.22,.45,wet));
        lit=mix(lit,water,smoothstep(.5-soft,.5+soft,wet));
    }

    // Walls between the rooms, from where the view is no higher than they are.
    let fall=max(-way.y,.0001)/level*40.; // for each room
    let high=1.6;
    let last=away*level/40.;
    let first=max(0.,last-high/fall);
    let on=select(vec2(-1),vec2(1),toward>=vec2(0.));
    let pace=1./max(abs(toward),vec2(1.e-5));
    let start=eye+toward*first;
    var room=vec2<i32>(floor(start));
    var next=first+select(fract(start),1.-fract(start),toward>=vec2(0.))*pace;
    for(var n=0;n<8;n++) {
        let y=select(1,0,next.x<next.y); // the axis along which it leaves a room
        let s=next[y];
        if s>=last {break;}
        let hit=eye+toward*s;
        // A wall belongs to the room northeast of it.
        var owner=room;
        owner[y]+=max(on[y],0);
        if ((country_room(owner)>>(22u+u32(y)))&1u)!=0u && abs(fract(hit[1-y])-.5)*40.>2.5 {
            let face=select(vec3(0.,0.,f32(on.y)),vec3(-f32(on.x),0.,0.),y==0);
            let stone=vec3(.40,.375,.325)*(.85+.3*country_noise(at+.25,2048.));
            let rise=(last-s)*fall;
            lit=daylit(mix(stone,vec3(.80,.86,.93),climate.ground.x*smoothstep(high-.3,high-.1,rise)),face,away*way);
            break;
        }
        next[y]+=pace[y];
        room[y]+=on[y];
    }
    let known=1.-smoothstep(14.5,16.5,rim);
    if known<1. {lit=mix(daylit(grown(),up,away*way),lit,known);}
    return mix(lit,end,gone);
}
// What the ground fades into, and from the end of the map to the mountains paler and
// darker meadows, and rows of trees, each twice as near as the last one.
fn far_land(ray:vec3<f32>)->vec3<f32> {
    let r=normalize(ray);
    let reach=max(1.,climate.land.w)/max(-r.y,.0001);
    let level=plain(ray,reach);
    let past=smoothstep(480.,720.,reach);
    if r.y>=0. || past<=0. {return level;}
    let away=r.xz/max(-r.y,.003);
    let size=vec3(.03,.1,.3);
    let fields=vec3(sky_noise(away*size.x+7.),sky_noise(away*size.y),sky_noise(away*size.z))-.5;
    // Toward the horizon first the small ones get too thin for the screen.
    let wide=smoothstep(vec3(0.),size*.006,vec3(r.y*r.y));
    let seen=exp(-2.*murk());
    var shade=vec3(1.+.7*seen*dot(fields*wide,vec3(.5,.3,.2))*past);
    let to=normalize(r.xz);
    for(var k=0u;k<5u;k++) {
        let near=f32(1u<<k);
        let place=to+19.*near;
        let foot=-.0040*near*(.75+.5*sky_noise(place*4.));
        if r.y<=foot-.0010 {continue;}
        let grove=smoothstep(.42,.62,sky_noise(place*7.+5.));
        if grove<=0. {continue;}
        let crown=.55*sky_noise(place*min(400.,1200./near))+.45*sky_noise(place*min(700.,3000./near));
        let top=foot+.0028*pow(near,.75)*grove*(.35+crown);
        let trees=grove*smoothstep(foot-.0010,foot,r.y)*(1.-smoothstep(top-.0008,top+.0008,r.y));
        shade*=mix(vec3(1.),vec3(.55,.63,.61),trees*(.45+.1*f32(k))*seen*past);
    }
    return level*shade;
}
// The light of a colour of the frame, and how the frame keeps a light.
fn linear(color:vec3<f32>)->vec3<f32> {let c=color*color; return c/(1.-min(.4*c,vec3(.9)));}
fn shown(light:vec3<f32>)->vec3<f32> {return sqrt(light/(1.+.4*light));}
// How high the snow of the mountains begins (km).
fn snow_line()->f32 {return mix(1.3+.8*cos(6.2831853*(climate.optics.z-.32)),0.,climate.ground.x);}
// What is left of a light `r` km away and `high` km up. The air is thickest over
// the plain. It takes the blue out of what comes through, and shines in the
// colour of the sky behind it.
fn through_air(lit:vec3<f32>,r:f32,high:f32,ray:vec3<f32>)->vec3<f32> {
    let thick=vec3(.026,.036,.053)+murk();
    let h=max(high,.004);
    let path=r*(thick*1.9*(1.-exp(-h/1.9))+(.08+murk())*.08*(1.-exp(-h/.08)))/h;
    let through=exp(-path);
    // After sunset the air down here lies in the shadow of the earth, and only
    // the blue above still lights it.
    let day=smoothstep(-.06,.22,climate.sun.y);
    let haze=linear(climate.haze.rgb+sunward(ray)*day);
    let veil=haze*mix(vec3(.74,.86,1.)*mix(.35,1.,day),vec3(1.),1.-through);
    return lit*through+veil*(1.-through);
}
// The mountains of ranges.wgsl without their shapes: woods, then rock, then snow.
fn slopes(ray:vec3<f32>)->vec3<f32> {
    let flat=max(length(ray.xz),.001);
    let up=max(ray.y,0.)/flat;
    // Low wooded hills stand before the high ones.
    let r=mix(4.2,13.,smoothstep(.03,.10,up));
    let high=up*r+.02;
    let line=snow_line();
    let stone=mix(vec3(.030,.050,.018),vec3(.165,.160,.125),smoothstep(.7,1.6,high));
    let ground=mix(stone,vec3(.80,.84,.90),.6*smoothstep(line-.1,line+.8,high));
    let n=vec3(-.6*ray.x/flat,.8,-.6*ray.z/flat);
    let beam=climate.solar.rgb*climate.solar.w*1.5*max(0.,dot(n,climate.sun.xyz));
    let above=climate.gain.w*mix(vec3(.55,.80,1.55),mix(vec3(1.),vec3(.72,.95,1.45),climate.solar.w),climate.sun.w);
    let moon=vec3(.09,.13,.21)*climate.optics.w*max(0.,dot(n,climate.moon.xyz));
    return shown(through_air(ground*(beam+.75*above+moon),r,high,ray));
}
// What a thing fades into that is far off: the plain, over the horizon the
// mountains until the weather hides them, and then the sky.
fn behind(ray:vec3<f32>)->vec3<f32> {
    let direction=normalize(ray);
    let up=direction.y;
    // Only the two narrow transition bands need more than one landscape.
    if up<=0. {return far_land(ray);}
    if up>=.24 {return heaven(direction)+sunward(ray);}
    let hills=slopes(ray);
    if up<.02 {return mix(far_land(ray),hills,smoothstep(0.,.02,up));}
    if up<=.12 {return hills;}
    return mix(hills,heaven(direction)+sunward(ray),smoothstep(.12,.24,up));
}
// How much a mountain hides of the sky that way.
fn hidden(ray:vec3<f32>)->f32 {
    let turn=fract(atan2(-ray.z,ray.x)/6.2831853)*64.;
    let a=u32(turn)%64u; let b=(a+1u)%64u;
    let rim=mix(climate.rims[a/4u][a%4u],climate.rims[b/4u][b%4u],fract(turn));
    return 1.-smoothstep(rim-.03,rim,ray.y/max(length(ray.xz),.01));
}
// Ground far off that looks along `face`, `rise` high over the datum. The lowest
// goes over into the plain.
fn distant(base:vec3<f32>,face:vec3<f32>,rise:f32,ray:vec3<f32>)->vec3<f32> {
    let away=length(ray);
    if rise<=1. {return plain(ray,away);}
    let air=heaven(ray/away)+sunward(ray);
    let lit=mix(daylit(base,face,ray),air,lost(away,rise));
    if rise>=17. {return lit;}
    return mix(lit,plain(ray,away),1.-smoothstep(1.,17.,rise));
}
// A mountain behind a thing, without its details: grass and woods, rock higher
// up, and the snow of the season.
fn hillside(ray:vec3<f32>,rise:f32)->vec3<f32> {
    let bare=mix(grown(),vec3(.15,.14,.13),smoothstep(20.,38.,rise)*(1.-climate.ground.x));
    let base=mix(bare,vec3(.80,.86,.93),smoothstep(45.,53.,rise));
    let toward=normalize(ray.xz+vec2(.001));
    return distant(base,normalize(vec3(-toward.x,1.8,-toward.y)),rise,ray);
}

// Broad occlusion underneath the ribcage and closer, darker contacts
// underneath each pad. The pads are in the animal's animated local frame.
fn paw_shade(p:vec3<f32>)->f32 {
    var dark=0.;
    for(var i=0u;i<16u;i+=4u) {
        let center=climate.companions[i];
        if center.w<=0. {break;}
        let d=p-center.xyz;
        if dot(d,d)>1.45 {continue;}
        let axis=climate.companions[i+1u].xy;
        let q=vec2(dot(d.xz,axis*vec2(1.,-1.)),dot(d.xz,axis.yx))/center.w;
        let body=q*vec2(1.79,3.04);
        var shade=.48*exp(-1.36*dot(body,body));
        for(var j=2u;j<4u;j++) {
            let pad=climate.companions[i+j];
            let dx=q.x-pad.xy;
            let dz=q.y-vec2(.1,-.1);
            let gap=dx*dx*78.+dz*dz*121.;
            shade+=.68*dot(exp(-gap),pad.zw);
        }
        dark=max(dark,shade*(1.-smoothstep(.09,.36,abs(d.y)/center.w)));
    }
    return 1.-min(.91,dark);
}

// Mix pigments at the material stage. This retains the surface lighting,
// local shade, wet film, season and snow cover from the generated world.
fn regional_color(source:vec3<f32>, pigment:vec3<f32>, amount:f32)->vec3<f32> {
    let value=dot(source,vec3(.2126,.7152,.0722));
    let transfer=mix(vec3(value),source,.19)*pigment;
    return mix(source,transfer,climate.region_stone.w*amount);
}

// How far a place lies under the roof of a cave, out of reach of the sky.
fn underground(p:vec3<f32>)->f32 {
    if climate.caves[0].z>1.5 {return 1.;} // down in the temple
    var deep=0.;
    for(var i=0u;i<8u;i+=2u) {
        let cave=climate.caves[i];
        if cave.z<.5 {break;} // caves_around packs nearest first, then zeros.
        let q=vec2(p.x-cave.x,cave.y-p.z);
        let edge=max(abs(q.x),abs(q.y));
        if edge>19.6 {continue;}
        let plane=climate.caves[i+1u];
        let ledge=plane.x+q.x*plane.y+q.y*plane.z+plane.w*(q.x*q.x-q.y*q.y)*.0025;
        // Between the lower and the upper face of the roof.
        let roof=ledge+7.7+3.1*(1.-edge*edge*.0025);
        deep=max(deep,(1.-smoothstep(roof-.4,roof+.4,p.y))*smoothstep(19.6,15.2,edge));
    }
    return deep;
}

// How much of the light of a sky by day is left: some of it stays for an hour after the
// sun is down, as in `SkyCycle::apply`.
fn skylight()->f32 {
    let high=climate.sun.y;
    let blue=smoothstep(-.30,-.10,high)*(1.-smoothstep(-.07,.06,high));
    return min(1.,(1.-climate.moon.w)*(.82+.18*climate.sun.w)+.41*blue);
}
// How far the lamps in the houses are turned on, at dusk or in a storm.
fn evening()->f32 {return 1.-smoothstep(.20,.60,climate.sun.w*(1.-.65*climate.air.z));}
// No two lamps burn alike, and neither do two rooms. Whole turns for the 40 m of a
// room: a lamp keeps its colour when the scene moves on to the next one.
fn flame_color(at:vec3<f32>)->vec3<f32> {
    return mix(vec3(1.,.50,.19),vec3(1.,.76,.48),fract(at.x*1.7+at.y*3.3+at.z*2.3));
}
// The light of one of `climate.lamps`. A negative height marks a headlamp, and says how
// far the road ahead of it is free.
const HEADLAMP=vec3<f32>(1.,.89,.70);
fn lamp_light(lamp:vec4<f32>,side:vec4<f32>)->vec3<f32> {
    return select(flame_color(lamp.xyz),HEADLAMP,side.w<0.)*lamp.w;
}
// How much of its light a headlamp sends along `way`, to a place `far` off. It is brightest
// just under the horizon, and next to nothing goes over that, into the eyes of others.
fn headlight(side:vec4<f32>,way:vec3<f32>,far:f32)->f32 {
    let ahead=dot(way.xz,side.xy);
    if ahead<.05 {return 0.;}
    let aside=(way.x*side.y-way.z*side.x)/ahead;
    let up=way.y/ahead;
    return exp(-9.*aside*aside)/(1.+90.*up*up)*(1.-.96*smoothstep(-.012,.022,up))
        *(1.-smoothstep(-side.w,.6-side.w,far));
}
// An eye gets used to how yellow they are, but not quite.
const LAMP=3.*vec3(1.,.78,.53);
fn glow(cell:vec2<i32>)->f32 {
    let i=cell.x+24*cell.y;
    return climate.light[1000+i/4][i%4];
}
// What a white face outside throws back of their light that falls out through
// windows, doors and holes, within four metres of the walls.
fn lamplight(p:vec3<f32>)->vec3<f32> {
    let ground=climate.house[0];
    let size=vec2(ground.z,ground.y)-ground.xw;
    let wide=abs(size);
    let on=evening()*(1.-smoothstep(1.5,3.5,p.y-climate.house[1].z));
    if on<=0. || wide.x<=0. {return vec3(0.);}
    let q=((p.xz-ground.xw)*sign(size)+4.)/(wide+8.)*24.-.5;
    if any(q<=vec2(0.)) || any(q>=vec2(23.)) {return vec3(0.);}
    let i=vec2<i32>(q); let f=q-floor(q);
    let much=mix(mix(glow(i),glow(i+vec2(1,0)),f.x),mix(glow(i+vec2(0,1)),glow(i+vec2(1)),f.x),f.y);
    return 1.7*on*much*LAMP*.31830989;
}
// Where the room under that roof ends. In a building of the city the pitch is the
// ceiling of one storey, below zero (RoomChunk::shelter).
fn ceiling()->f32 {return select(climate.house[1].x,-climate.house[1].w,climate.house[1].w<0.);}
// How far a place lies in a house, between its walls and under what is left of
// its roof (masonry::Hall).
fn indoors(p:vec3<f32>)->f32 {
    let ground=climate.house[0]; let roof=climate.house[1];
    if roof.y<=0. {return 0.;}
    let wall=min(p.xz-ground.xy,ground.zw-p.xz);
    let size=ground.zw-ground.xy;
    let eaves=select(wall.x,wall.y,size.x>size.y);
    return roof.y*smoothstep(-.09,-.03,min(wall.x,wall.y))
        *(1.-smoothstep(0.,.06,p.y-roof.x-max(0.,roof.w)*max(eaves,0.)));
}

// How much of itself one of the 5×5 rooms shows. The halls of the temple have an end of their
// own.
fn room_present(at:vec2<i32>)->f32 {
    if climate.caves[0].z>1.5 {return 1.;}
    if any(at<vec2(0)) || any(at>vec2(4)) {return 0.;}
    let i=at.x+5*at.y;
    return climate.present[i/4][i%4];
}
// The same for what stands at a place. A wall between two rooms stands in the one closer
// to the hero.
fn present(p:vec3<f32>)->f32 {
    let q=p.xz-.3*sign(p.xz-climate.wonder.zw);
    return room_present(vec2<i32>(floor(vec2(q.x,-q.y)*.025+2.5)));
}
// The same for the ground there, which goes over into that of the next room.
fn ground_present(p:vec3<f32>)->f32 {
    let q=vec2(p.x,-p.z)*.025+2.5;
    let i=vec2<i32>(floor(q)); let f=fract(q)-.5;
    let own=room_present(i);
    let k=1.-smoothstep(vec2(.3),vec2(.5),abs(f));
    let next=vec2<i32>(sign(f));
    return min(own,min(max(room_present(i+vec2(next.x,0)),k.x),max(room_present(i+vec2(0,next.y)),k.y)));
}

// How far a place lies in an old wood, under its leaves.
fn wood_room(at:vec2<i32>)->f32 {
    if any(at<vec2(0)) || any(at>vec2(4)) {return 0.;}
    let i=at.x+5*at.y;
    let bits=u32(select(climate.woods.x,climate.woods.y,i>=15));
    return f32((bits>>u32(i%15))&1u);
}
fn wooded(p:vec3<f32>)->f32 {
    if climate.woods.x+climate.woods.y==0. {return 0.;}
    let q=vec2(p.x,-p.z)*.025+2.;
    let i=vec2<i32>(floor(q));
    // It ends within a few metres of the edge of a room.
    let k=smoothstep(vec2(.42),vec2(.58),fract(q));
    let south=mix(wood_room(i),wood_room(i+vec2(1,0)),k.x);
    let north=mix(wood_room(i+vec2(0,1)),wood_room(i+vec2(1)),k.x);
    return mix(south,north,k.y)*(1.-smoothstep(7.,12.,p.y));
}

// Maps the rolling room window into the same 10 m lattice as the local
// snow budget. Render Z runs south. The authority's horizontal Y runs north.
fn deposit_node(cell:vec2<u32>)->vec2<f32> {
    let i=cell.x+cell.y*21u;
    let values=unpack4x8unorm(climate.weather_pages[i/4u][i%4u]);
    return mix(values.xy,values.zw,climate.deposits.y);
}
// How far a place lies below a roof without walls, like a porch or a colonnade.
fn roof_over(cell:vec2<i32>,y:f32)->f32 {
    if any(cell<vec2(0)) || any(cell>vec2(63)) {return 0.;}
    let i=u32(cell.x+64*cell.y);
    let high=(climate.roofs[i/16u][(i/4u)%4u]>>(8u*(i%4u)))&255u;
    return smoothstep(.5,.8,f32(high)/12.-2.-y);
}
fn sheltered(p:vec3<f32>)->f32 {
    if climate.shelter.z<.5 {return 0.;}
    let q=vec2(p.x-climate.shelter.x,-p.z-climate.shelter.y)*2.-.5;
    if any(q<vec2(-1.)) || any(q>vec2(64.)) {return 0.;}
    let i=vec2<i32>(floor(q)); let f=q-floor(q);
    return mix(mix(roof_over(i,p.y),roof_over(i+vec2(1,0),p.y),f.x),
        mix(roof_over(i+vec2(0,1),p.y),roof_over(i+vec2(1),p.y),f.x),f.y);
}
// How raindrops tilt standing water at a place of the ground: each cell of 16 cm
// is hit again and again, and a ring runs out from there.
fn dripped(p:vec2<f32>,pixel:f32)->vec2<f32> {
    let seen=climate.field.z*(1.-smoothstep(.006,.02,pixel));
    if seen<=0. {return vec2(0.);}
    var tilt=vec2(0.);
    for(var k=0;k<2;k++) {
        let q=p*6.2+f32(k)*vec2(3.37,7.61);
        let own=fract(sin(dot(floor(q),vec2(127.1,311.7)))*43758.5453);
        let clock=climate.field.x*1.3+own;
        let hit=fract(sin((floor(clock)+own)*vec2(78.233,39.425))*24634.6345);
        let to=fract(q)-.5-.4*(hit-.5);
        let away=max(length(to),1.e-4);
        let run=away-.42*fract(clock);
        tilt+=to/away*sin(70.*run)*exp(-520.*run*run)*(1.-fract(clock));
    }
    return .35*seen*tilt;
}
// Snow is all but white, and what is blue about it is the light of the sky. This is less than
// it throws back: an eye that looks at it takes in less of everything.
const SNOW=vec3<f32>(.58,.605,.635);
fn deposition(position:vec3<f32>)->vec2<f32> {
    let open=(1.-underground(position))*(1.-indoors(position))*(1.-.95*sheltered(position));
    if climate.deposits.x<.5 { return vec2(climate.ground.x,climate.haze.w)*open; }
    let p=clamp(vec2(position.x,-position.z)*.1+10.,vec2(0.),vec2(20.));
    let i=min(vec2<u32>(p),vec2(19u));
    let f=p-vec2<f32>(i);
    return open*mix(mix(deposit_node(i),deposit_node(i+vec2(1u,0u)),f.x),
        mix(deposit_node(i+vec2(0u,1u)),deposit_node(i+vec2(1u,1u)),f.x),f.y);
}
