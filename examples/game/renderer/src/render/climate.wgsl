// Matches Environment::advance. All landscape passes use the same snapshot.
const PRINTS=128;
struct Footing {
    center: vec4<f32>, // position and scale
    guide: vec4<f32>,  // heading, signed camera rank and lift
    pads: array<vec4<f32>,4>, // local position and weight
    floor: vec4<f32>,  // grade, seated weight and ground contact
    brush: array<vec4<f32>,5>, // low tail centres and radii
}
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
    fog: vec4<f32>, // where haze begins and is complete, how far plants are drawn, pet portrait span (m, 0 off)
    region_stone: vec4<f32>, // normalized pigment RGB, optional material strength
    region_earth: vec4<f32>,
    region_timber: vec4<f32>,
    region_canopy: vec4<f32>,
    region_accent: vec4<f32>,
    prints: array<vec4<f32>,PRINTS>, // footprints (tracks::Tracks::uniforms), 0 after the last
    // Where a laser burnt something: XYZ, and one more than how long ago (s), the
    // latest one first, 0 after the last.
    burns: array<vec4<f32>,24>,
    // Local flash position and strength, then radius, roof, seat and age.
    impact: array<vec4<f32>,2>,
    // The caves nearest to the hero: middle XZ and whether there is one, then
    // the height, slopes and bend of the ledge (mobpit::cavern::Cave::plane).
    caves: array<vec4<f32>,8>,
    // The closest house: the ground that it covers inside of its walls, from and
    // to, then the height of its eaves, how much of its roof is left, the height
    // of its floor and the roof pitch. Negative marks a flat city ceiling. Then from where to
    // where the floor between its two storeys is, if it has those, and the ground of a room in
    // front of it, or its own again.
    house: array<vec4<f32>,4>,
    // How much light there is at places in it and where it comes from: that of the
    // day, then that of its lamps, then how much of that falls out on 24×24 places
    // of the ground, how open 48×12 places of each wall are, where walls stand
    // between the places along x and then along y, four in each, and what patches of
    // sun throw on to the places (masonry::daylight).
    light: array<vec4<f32>,2470>,
    woods: vec4<f32>, // which of 5x5 rooms are old wood: 15 bits, then 10, and how high the hero's feet are
    // Road contacts in camera-relative room coordinates. Counts, then
    // two vectors per vehicle and one per person, then 32 paired tyre paths.
    // The extension stores the four road heights and gaps per car, then
    // the heel/toe coordinates and heights per posed person.
    contacts: array<vec4<f32>,225>,
    companions: array<Footing,4>,
    // Town flag and solar hour. Local light records live in a separate
    // storage buffer shared by the surfaces and the air.
    lamps: vec4<f32>,
    // How steeply the eye looks up to the land behind what fades, 64 ways around
    // from +X toward -Z (Land::rims).
    rims: array<vec4<f32>,16>,
    // The rooms as far as one sees (country.rs): that of the hero in the 32×32
    // after which noise repeats, then 31×31 around it, from the southwest on.
    rooms: array<vec4<u32>,242>,
    // How much of itself each of the 5×5 rooms around the hero shows, from the southwest
    // on. What it does not is seen as from afar.
    present: array<vec4<f32>,7>,
    deposits: vec4<f32>, // live clock, fraction between the two samples
    weather_pages: array<vec4<u32>,111>, // 21×21 packed snow/wetness pairs
    shelter: vec4<f32>, // where the map of that house's roofs begins, whether there is one
    roofs: array<vec4<u32>,256>, // 64×64 heights, half a metre apart (rain::Shelter)
    overcast: vec4<f32>, // where the next two maps begin XZ
    beholder: vec4<f32>, // eye XZ, scene-linear photographic mode, spare
    cloud_views: array<vec4<f32>,2>, // page capture displacement XYZ, layer height above eye
    // How much of the sun the clouds take at 64×64 places 5 m apart, and at as many
    // 40 m apart (overcast.wgsl).
    shades: array<vec4<u32>,512>,
};
@group(1) @binding(0) var<uniform> climate: Climate;

// Most landscape pigments were authored using display RGB. Decode at the
// material boundary in Play before fog, blending, transport and development.
// Above reference white preserve the slope of the sRGB transfer, so old HDR
// emitters remain luminous without a new arbitrary clamp.
fn cinematic()->bool {return climate.beholder.z>.5;}
fn palette_radiance(color:vec3<f32>)->vec3<f32> {
    if !cinematic() {return color;}
    let c=max(color,vec3(0.));
    let unit=min(c,vec3(1.));
    return select(unit/12.92,pow((unit+.055)/1.055,vec3(2.4)),unit>vec3(.04045))
        +max(c-1.,vec3(0.))*(2.4/1.055);
}
// Inverse transfer for the existing distant-land palette functions, whose
// outputs are decoded by their receiving material.
fn radiance_palette(light:vec3<f32>)->vec3<f32> {
    let c=max(light,vec3(0.));
    let unit=min(c,vec3(1.));
    return select(12.92*unit,1.055*pow(unit,vec3(1./2.4))-.055,unit>vec3(.0031308))
        +max(c-1.,vec3(0.))*(1.055/2.4);
}
fn palette_output(c:vec4<f32>)->vec4<f32> {return vec4(palette_radiance(c.rgb),c.a);}
// Blended volumes authored premultiplied RGB must recover straight colour
// before decoding. Additive-only bursts keep their emission when alpha is zero.
fn palette_premultiplied(c:vec4<f32>)->vec4<f32> {
    if !cinematic() {return c;}
    if c.a<=.001 {return palette_output(c);}
    return vec4(palette_radiance(c.rgb/c.a)*c.a,c.a);
}
// The sky model already computes linear light. Keep the old authored sky
// finish for compatibility while the cinematic camera receives its radiance.
fn sky_output(light:vec3<f32>)->vec3<f32> {
    if cinematic() {return light;}
    return shown(light);
}

// The pressure front lifts dust along the ground. The brighter, shorter
// pulse lights the faces looking into the fireball. Stop at the soffit.
fn impact_light(c:vec3f,p:vec3f,n:vec3f,view:mat4x4f)->vec3f {
    let flash=climate.impact[0];
    if flash.w<=0. {return c;}
    let limits=climate.impact[1];
    let d=(flash.xyz-p)/limits.x;
    let r2=dot(d,d);
    if r2>=16. || p.y>limits.y+.02 {return c;}
    let face=max(0.,dot(n,(view*vec4f(d,0.)).xyz)*inverseSqrt(r2+.012));
    let front=length(d.xz)-2.8*(1.-exp(-9.*limits.w));
    let lip=exp(-42.*front*front-2.1*abs(p.y-limits.z));
    let glow=(.43+2.75*face)/(1.+1.38*r2)+.92*lip;
    let intensity=flash.w*glow*(1.-smoothstep(6.,16.,r2));
    return c+(c+.14)*vec3f(2.42,1.08,.32)*intensity;
}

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
// Only the fitting room has lamps of a stated size (stage.wgsl).
const STAGE:bool=false;
// The grain of a figure turns with the frames that the temporal pass adds up (`vesper_frame`).
var<private> grain_turned:f32=0.;
fn grain_turn()->f32{return grain_turned;}
fn turn_grain(to:f32){grain_turned=to;}
fn softbox(lamp:u32,at:vec3<f32>,ray:vec3<f32>,rough:vec2<f32>)->f32{return 0.;}
// How much of the sun the clouds leave to a place.
fn below_clouds(at:vec3<f32>)->f32 {
    let p=(at.xz-climate.overcast.xy)/5.;
    let out=abs(p-31.5);
    let wide=smoothstep(22.,31.,max(out.x,out.y));
    var shade=0.;
    if wide<1. {shade=(1.-wide)*shade_at(p,0u);}
    if wide>0. {shade+=wide*shade_at((at.xz-climate.overcast.zw)/40.,4096u);}
    if cinematic() {shade*=1.-smoothstep(307.,640.,at.y);}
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
// Mean density along a straight ray through an exponential layer, symmetric
// in its endpoints and well defined at grazing incidence. Below the plain the
// atmosphere retains sea-level density instead of growing without bound.
fn layer_density(start:f32,end:f32,height:f32)->f32 {
    let low=max(0.,min(start,end));
    let span=abs(max(0.,start)-max(0.,end))/height;
    let mean=select((1.-exp(-span))/max(span,.0001),1.-.5*span,span<.01);
    return exp(-low/height)*mean;
}
// A high, blue molecular layer and a shallow layer of aerosol and suspended
// droplets. Lengths are in metres throughout, from a room to the far ranges.
fn optical_depth(away:f32,start:f32,end:f32)->vec3<f32> {
    let molecular=layer_density(start,end,4600.);
    let aerosol=layer_density(start,end,110.);
    let fog=layer_density(start,end,32.);
    let wet=clamp(climate.field.z*1.3+climate.air.z+climate.heat.x,0.,1.);
    // Most of the extinction that separates neighbouring streets is in
    // the bottom 32 m. Applying it at altitude erases even the near ridges.
    return max(away,0.)*(molecular*vec3(.000012,.000024,.000052)
        +aerosol*(vec3(.00022,.00025,.00029)+.0065*wet)
        +fog*(.00068+.085*climate.air.y*climate.air.y));
}
// The horizon uniform was stored with the sky model's original transfer curve.
// Scattered radiance must be recovered using that curve, just like the dome.
fn horizon_radiance(ray:vec3<f32>)->vec3<f32> {
    return linear(max(hazy(ray),vec3(0.)));
}
fn aerial_scatter(ray:vec3<f32>,optical:vec3<f32>)->vec3<f32> {
    let path=dot(optical,vec3(.25,.60,.15));
    // Short paths scatter blue; multiple scattering whitens the far horizon.
    // Water droplets scatter all wavelengths. Along the sun's low ray, the
    // light entering the layer has already been reddened.
    let wet=clamp(climate.field.z+climate.heat.x+climate.air.y+climate.air.z,0.,1.);
    let angle=max(0.,dot(normalize(ray+vec3(.00001)),climate.sun.xyz));
    let low=climate.air.w*pow(angle,4.);
    let short=mix(vec3(.48,.62,.79),vec3(.82,.91,1.),wet);
    let tint=mix(mix(short,vec3(.96,.75,.60),low*(1.-wet)),vec3(1.),smoothstep(.85,3.2,path));
    return horizon_radiance(ray)*tint;
}
fn aerial_perspective(lit:vec3<f32>,ray:vec3<f32>,away:f32,start:f32,end:f32,open:f32)->vec3<f32> {
    let depth=optical_depth(away,start,end)*open;
    let transmit=exp(-depth);
    return lit*transmit+aerial_scatter(ray,depth)*(1.-transmit);
}
// How much of what is so far off is lost in the air. Fog lies on the ground, and
// what stands `rise` high in the distance is seen mostly over it.
fn lost(away:f32,rise:f32)->f32 {
    if cinematic() {
        let depth=optical_depth(away,climate.land.w,rise);
        return 1.-exp(-dot(depth,vec3(.25,.60,.15)));
    }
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
        SNOW,clamp(climate.ground.x*1.4,0.,1.));
}
const COUNTRY=31;
fn country_room(i:vec2<i32>)->u32 {
    if any(i<vec2(0)) || any(i>=vec2(COUNTRY)) {return 3u<<16u;}
    let k=u32(i.x+COUNTRY*i.y);
    return climate.rooms[1u+k/4u][k%4u];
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
// Where on the map a view of level ground ends that is `away` long.
fn country_at(way:vec3<f32>,away:f32)->vec2<f32> {
    return vec2(climate.beholder.x,-climate.beholder.y)/40.+COUNTRY*.5+vec2(way.x,-way.z)*away/40.;
}
// Level ground so far away, on the whole: the color of its room. What stands before the
// land goes over into this. The land itself, and all there is on it, is in country.wgsl.
fn plain(ray:vec3<f32>,away:f32)->vec3<f32> {
    let way=normalize(ray);
    let soil=country_soil(country_room(vec2<i32>(floor(country_at(way,away)))));
    let base=mix(mix(soil.rgb,vec3(.34,.27,.12),.75*climate.grass.y*(1.-.5*soil.a)),
        SNOW,clamp(climate.ground.x*1.4,0.,1.));
    return mix(daylit(base,vec3(0.,1.,0.),away*way),land_end(ray),lost(away,0.));
}
// What the haze ends in that way.
fn land_end(ray:vec3<f32>)->vec3<f32> {
    let land=climate.land.rgb+mix(.08,.3,climate.sun.w)*sunward(ray);
    // Ground that disappears along a grazing sightline merges into its own
    // horizon; retain some dark ground where the eye looks down from flight.
    if cinematic() {
        let grazing=.86*(1.-smoothstep(.02,.36,-normalize(ray+vec3(.00001)).y));
        return radiance_palette(mix(palette_radiance(land),horizon_radiance(ray),grazing));
    }
    return land;
}
// What the ground fades into, and from the end of the map to the mountains paler and
// darker meadows, and rows of trees, each twice as near as the last one.
fn far_land(ray:vec3<f32>)->vec3<f32> {
    let r=normalize(ray);
    return meadows(r)*plain(r,land_ahead(r));
}
fn land_ahead(r:vec3<f32>)->f32 {return max(1.,climate.land.w)/max(-r.y,.0001);}
fn meadows(r:vec3<f32>)->vec3<f32> {
    let past=smoothstep(480.,720.,land_ahead(r));
    if r.y>=0. || past<=0. {return vec3(1.);}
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
    return shade;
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
    if cinematic() {
        let start=climate.land.w;
        let end=high*1000.;
        let away=length(vec2(r*1000.,end-start));
        return aerial_perspective(lit,ray,away,start,end,1.);
    }
    let thick=vec3(.026,.036,.053)+murk();
    let h=max(high,.004);
    let path=r*(thick*1.9*(1.-exp(-h/1.9))+(.08+murk())*.08*(1.-exp(-h/.08)))/h;
    let through=exp(-path);
    // After sunset the air down here lies in the shadow of the earth, and only
    // the blue above still lights it.
    let day=smoothstep(-.06,.22,climate.sun.y);
    let tint=climate.haze.rgb+sunward(ray)*day;
    let haze=select(linear(tint),palette_radiance(tint),cinematic());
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
    let light=through_air(ground*(beam+.75*above+moon),r,high,ray);
    if cinematic() {return radiance_palette(light);}
    return shown(light);
}
// What a thing fades into that is far off: the plain, over the horizon the
// mountains until the weather hides them, and then the sky.
fn behind(ray:vec3<f32>)->vec3<f32> {
    let direction=normalize(ray);
    let up=direction.y;
    // Only the two narrow transition bands need more than one landscape. Each is asked
    // for in one place, as a shader takes in all of it wherever it is.
    var other=vec3(0.);
    if up<.02 {other=far_land(ray);}
    if up<=0. {return other;}
    if up>.12 {other=heaven(direction)+sunward(ray);}
    if up>=.24 {return other;}
    let hills=slopes(ray);
    if up<.02 {return mix(other,hills,smoothstep(0.,.02,up));}
    if up<=.12 {return hills;}
    return mix(hills,other,smoothstep(.12,.24,up));
}
// How much a mountain hides of the sky that way.
fn hidden(ray:vec3<f32>)->f32 {
    let turn=fract(atan2(-ray.z,ray.x)/6.2831853)*64.;
    let a=u32(turn)%64u; let b=(a+1u)%64u;
    let rim=mix(climate.rims[a/4u][a%4u],climate.rims[b/4u][b%4u],fract(turn));
    return 1.-smoothstep(rim-.03,rim,ray.y/max(length(ray.xz),.01));
}
// Ground far off that looks along `face`, `rise` high over the datum. The lowest
// goes over into the plain: A says how much of it.
fn distant(base:vec3<f32>,face:vec3<f32>,rise:f32,ray:vec3<f32>)->vec4<f32> {
    if rise<=1. {return vec4(0.,0.,0.,1.);}
    let away=length(ray);
    let lit=daylit(base,face,ray);
    let coverage=1.-smoothstep(1.,17.,rise);
    if cinematic() {
        let scattered=aerial_perspective(palette_radiance(lit),ray,away,climate.land.w,rise,1.);
        return vec4(radiance_palette(scattered),coverage);
    }
    let air=heaven(ray/away)+sunward(ray);
    return vec4(mix(lit,air,lost(away,rise)),coverage);
}
// A mountain behind a thing, without its details: grass and woods, rock higher
// up, and the snow of the season.
fn hillside(ray:vec3<f32>,rise:f32)->vec3<f32> {
    let bare=mix(grown(),vec3(.15,.14,.13),smoothstep(20.,38.,rise)*(1.-climate.ground.x));
    let base=mix(bare,SNOW,smoothstep(45.,53.,rise));
    let toward=normalize(ray.xz+vec2(.001));
    let seen=distant(base,normalize(vec3(-toward.x,1.8,-toward.y)),rise,ray);
    if seen.a<=0. {return seen.rgb;}
    return mix(seen.rgb,plain(ray,length(ray)),seen.a);
}

// The low tail can rest well beyond the body on either side of a
// bank. Measure distance to the moving links in the animal's frame.
fn brush_weight(i:u32,at:vec2<f32>,grade:vec2<f32>,margin:vec2<f32>)->f32 {
    var prev=climate.companions[i].brush[0];
    if prev.w==0. {return 0.;}
    var weight=0.;
    for(var j=1u;j<5u;j++) {
        let tip=climate.companions[i].brush[j];
        let reach=tip.xz-prev.xz;
        let t=saturate(dot(at-prev.xz,reach)/max(.0001,dot(reach,reach)));
        let near=mix(prev,tip,t);
        let slack=near.y-near.w-dot(grade,near.xz);
        let down=1.-smoothstep(.024,.122,slack);
        let edge=length(at-near.xz)-near.w;
        weight=max(weight,down*(1.-smoothstep(margin.x,margin.y,edge)));
        prev=tip;
    }
    return weight;
}

// The rump takes over from the hind feet as the animal sits.
fn rest_load(at:vec2<f32>,ground:vec4<f32>)->f32 {
    let seat=at-vec2(clamp(at.x,-.208,.008),0.);
    let load=ground.z*(1.-smoothstep(.155,.246,length(seat)));
    return max(load,brush_weight(0u,at,ground.xy,vec2(.012,.083)));
}

// Keep the shadow on the receiving surface nearest the support, so a
// bridge cannot cast its contacts onto a lower floor at the same XZ.
fn ground_layer(gap:f32)->f32 {
    return (1.-smoothstep(.025,.17,gap))*smoothstep(-.085,-.015,gap);
}
fn shoe_contact(p:vec3f,line:vec4f,heights:vec2f)->f32 {
    let axis=line.zw-line.xy;
    let d=p.xz-line.xy;
    let t=clamp(dot(d,axis)/max(dot(axis,axis),.00001),0.,1.);
    let offset=d-t*axis;
    let slip=mix(heights.x,heights.y,t)-p.y;
    let heel=exp(-dot(d,d)/.0054)*ground_layer(heights.x-p.y);
    let toe=d-axis;
    let ball=exp(-dot(toe,toe)/.0064)*ground_layer(heights.y-p.y);
    let sole=exp(-dot(offset,offset)/.0069)*ground_layer(slip);
    return max(.72*max(heel,ball),.62*sole);
}
fn foot_contact(p:vec3f)->f32 {
    var dark=0.;
    for(var i=0u;i<u32(climate.contacts[0].y);i++) {
        let person=climate.contacts[33u+i];
        let d=p.xz-person.xy;
        let rr=dot(d,d);
        if rr>1.8 {continue;}
        let gap=person.w-p.y;
        if person.z>0. {
            let weight=ground_layer(gap);
            dark=max(dark,weight*.55*exp(-.87*rr/(person.z*person.z)));
            continue;
        }
        // Light can reach the ground between the feet. The low broad
        // occlusion of the body is supplemented by the two sole shapes.
        let broad=.21*ground_layer(gap)*exp(-.87*rr/(person.z*person.z));
        let at=177u+3u*i;
        let height=climate.contacts[at+2u];
        let left=shoe_contact(p,climate.contacts[at],height.xy);
        let right=shoe_contact(p,climate.contacts[at+1u],height.zw);
        dark=max(dark,broad+(1.-broad)*max(left,right));
    }
    return dark;
}

fn vehicle_track(dims:vec4f)->f32 {
    // Half-track of the car or truck; single-track vehicles share the two
    // side slots at the wheel centre (traffic::ground::wheel_points).
    return select(0.,select(.772,.808,dims.y>.92),dims.y>.71);
}
fn vehicle_bed(p:vec2f,dims:vec4f,track:f32,heights:vec4f)->f32 {
    let f=clamp(.5+.5*p/vec2(max(dims.z,.01),max(track,.01)),vec2(-.25),vec2(1.25));
    return mix(mix(heights.z,heights.w,f.y),mix(heights.x,heights.y,f.y),f.x);
}
fn vehicle_contact(p:vec3f,local:vec2f,dims:vec4f,i:u32)->f32 {
    let at=145u+2u*i;
    let heights=climate.contacts[at];
    let gaps=climate.contacts[at+1u];
    let track=vehicle_track(dims);
    let wide=step(.71,dims.y);
    let edge=abs(local);
    // Broad occlusion drops out as the chassis leaves the ground.
    let h=vehicle_bed(local,dims,track,heights);
    let gap=vehicle_bed(local,dims,track,min(vec4(.72),gaps));
    let layer=1.-smoothstep(.035,.23,abs(p.y-h));
    let body=vec2(max(0.,edge.x-.92*dims.z),max(0.,edge.y-.61*dims.y))
        /(vec2(.11)+.58*dims.xy*vec2(.56,1.));
    let under=exp(-1.65*dot(body,body))*mix(.29,.64,wide)
        *layer*(1.-smoothstep(.03,.5,gap));
    // Four small dark cores, each at the height and load of its own tyre.
    // Each vanishes when its wheel is airborne, even if the other three
    // stay on the road. The raised lip or rut is sampled on the CPU.
    let k=select(2u,0u,local.x>=0.)+select(0u,1u,local.y>=0.);
    let lift=gaps[k];
    let wheel=vec2(edge.x-dims.z,edge.y-track);
    let size=vec2(.13,mix(.052,.09,wide))+.1*min(.13,lift);
    let q=wheel/size;
    let tread=.86*exp(-1.2*dot(q,q))*(1.-smoothstep(.018,.16,lift))
        *(1.-smoothstep(.018,.13,abs(p.y-heights[k])));
    return max(under,tread);
}
fn vehicle_shadow(p:vec3f)->f32 {
    var dark=0.;
    for(var i=0u;i<u32(climate.contacts[0].x);i++) {
        let v=climate.contacts[1u+2u*i];
        let d=p.xz-v.xy;
        if dot(d,d)>16. {continue;}
        let dims=climate.contacts[2u+2u*i];
        let local=vec2(dot(d,v.zw),dot(d,vec2(-v.w,v.z)));
        dark=max(dark,vehicle_contact(p,local,dims,i));
    }
    return dark;
}
fn ground_contact(p:vec3f)->f32 {
    return max(foot_contact(p),vehicle_shadow(p));
}

// The broad shadow under the ribcage softens with lift. Pads, haunches
// and brush block some of the remaining light. Take the strongest of
// those contacts so that close feet still leave visible ground between.
fn paw_shade(p:vec3<f32>)->f32 {
    var dark=0.;
    for(var i=0u;i<4u;i++) {
        let center=climate.companions[i].center;
        if center.w<=0. {break;}
        let d=p-center.xyz;
        if dot(d,d)>1.45 {continue;}
        let guide=climate.companions[i].guide;
        let floor=climate.companions[i].floor;
        let q=vec2(dot(d.xz,guide.xy*vec2(1.,-1.)),dot(d.xz,guide.yx))/center.w;
        let up=d.y/center.w;
        let h=abs(up-dot(q,floor.xy));
        let body=q*vec2(1.79,3.04);
        let broad=.312*exp(-1.36*dot(body,body))*(1.-smoothstep(.09,.36,h+guide.w));
        var contact=0.;
        if floor.w>0. {
            for(var j=0u;j<4u;j++) {
                let pad=climate.companions[i].pads[j];
                let diff=q-pad.xz;
                let gap=dot(diff*diff,vec2(138.,236.));
                let level=abs(up-pad.y-dot(diff,floor.xy));
                let press=pad.w*(1.-smoothstep(.028,.116,level));
                contact=max(contact,.67*exp(-gap)*press);
            }
            if h<.16 {
                let hip=(q+vec2(.143,0.))*vec2(5.26,6.8);
                let seat=.63*floor.z*exp(-dot(hip,hip));
                let tail=.49*brush_weight(i,q,floor.xy,vec2(-.018,.064));
                contact=max(contact,max(seat,tail)*(1.-smoothstep(.03,.16,h)));
            }
        }
        dark=max(dark,broad+(1.-broad)*contact*floor.w);
    }
    return 1.-dark;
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
    let ground=grounds();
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
// The floor and the ceiling of the storey at a height.
fn storey(y:f32)->vec2<f32> {
    let all=vec2(climate.house[1].z,ceiling()); let between=climate.house[2].xy;
    if between.x==between.y {return all;}
    return select(vec2(between.y,all.y),vec2(all.x,between.x),y<.5*(between.x+between.y));
}
// Which of the five heights at which the light in a house is known one is. Of two storeys
// the lower one has three, and nothing of the other one gets through the floor between them.
fn height(y:f32)->f32 {
    let lo=climate.house[1].z; let hi=ceiling(); let between=climate.house[2].xy;
    if between.x==between.y {return clamp((y-lo)/(hi-lo)*5.-.5,0.,3.999);}
    let low=clamp((y-lo)/(between.x-lo)*3.-.5,0.,2.);
    let high=clamp((y-between.y)/(hi-between.y)*2.+2.5,3.,3.999);
    return mix(low,high,clamp((y-between.x)/(between.y-between.x),0.,1.));
}
// How far a place lies in a house, between its walls and under what is left of
// its roof (masonry::Hall).
fn indoors(p:vec3<f32>)->f32 {
    if climate.house[1].y<=0. {return 0.;}
    let size=climate.house[0].zw-climate.house[0].xy; let long=size.x>size.y;
    return max(under_roof(p,climate.house[0],long),under_roof(p,climate.house[3],!long));
}
// The same for one of its two rooms, whose ceiling rises across it or along it.
fn under_roof(p:vec3<f32>,ground:vec4<f32>,rises_z:bool)->f32 {
    let roof=climate.house[1];
    let wall=min(p.xz-ground.xy,ground.zw-p.xz);
    let eaves=select(wall.x,wall.y,rises_z);
    return roof.y*smoothstep(-.09,-.03,min(wall.x,wall.y))
        *(1.-smoothstep(0.,.06,p.y-roof.x-max(0.,roof.w)*max(eaves,0.)));
}
// The ground around both of them, where the light is known.
fn grounds()->vec4<f32> {
    return vec4(min(climate.house[0].xy,climate.house[3].xy),max(climate.house[0].zw,climate.house[3].zw));
}
// How far a place is beside both.
fn off_grounds(p:vec2<f32>)->f32 {
    let main=max(climate.house[0].xy-p,p-climate.house[0].zw);
    let ahead=max(climate.house[3].xy-p,p-climate.house[3].zw);
    return min(max(main.x,main.y),max(ahead.x,ahead.y));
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
const SNOW=vec3<f32>(.595,.605,.612);
fn deposition(position:vec3<f32>)->vec2<f32> {
    let open=(1.-underground(position))*(1.-indoors(position))*(1.-.95*sheltered(position));
    if climate.deposits.x<.5 { return vec2(climate.ground.x,climate.haze.w)*open; }
    let p=clamp(vec2(position.x,-position.z)*.1+10.,vec2(0.),vec2(20.));
    let i=min(vec2<u32>(p),vec2(19u));
    let f=p-vec2<f32>(i);
    return open*mix(mix(deposit_node(i),deposit_node(i+vec2(1u,0u)),f.x),
        mix(deposit_node(i+vec2(0u,1u)),deposit_node(i+vec2(1u,1u)),f.x),f.y);
}
