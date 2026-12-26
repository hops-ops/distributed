// Matches Environment::advance. All landscape passes use the same snapshot.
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
    region_stone: vec4<f32>, // normalized pigment RGB, optional material strength
    region_earth: vec4<f32>,
    region_timber: vec4<f32>,
    region_canopy: vec4<f32>,
    region_accent: vec4<f32>,
    prints: array<vec4<f32>,64>, // footprints: XZ, heading, length in cm + freshness
    // The caves nearest to the hero: middle XZ and whether there is one, then
    // the height, slopes and bend of the ledge (mobpit::cavern::Cave::plane).
    caves: array<vec4<f32>,8>,
    // The closest house: the ground that it covers inside of its walls, from and
    // to, then the height of its eaves, how much of its roof is left, the height
    // of its floor and the roof pitch. Negative marks a flat city ceiling.
    house: array<vec4<f32>,2>,
    woods: vec4<f32>, // which of 5x5 rooms are old wood: 15 bits, then 10
    // Road contacts in camera-relative room coordinates. Counts, then
    // two vectors per vehicle and one per person, then 32 paired tyre paths
    // with a midpoint and freshness followed by the two wheel paths.
    contacts: array<vec4<f32>,145>,
    companions: array<vec4<f32>,16>, // four animals, four vectors each
    deposits: vec4<f32>, // live clock, fraction between the two samples
    weather_pages: array<vec4<u32>,111>, // 21×21 packed snow/wetness pairs
};
@group(1) @binding(0) var<uniform> climate: Climate;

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
        if cave.z<.5 {continue;}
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
fn deposition(position:vec3<f32>)->vec2<f32> {
    let open=(1.-underground(position))*(1.-indoors(position));
    if climate.deposits.x<.5 { return vec2(climate.ground.x,climate.haze.w)*open; }
    let p=clamp(vec2(position.x,-position.z)*.1+10.,vec2(0.),vec2(20.));
    let i=min(vec2<u32>(p),vec2(19u));
    let f=p-vec2<f32>(i);
    return open*mix(mix(deposit_node(i),deposit_node(i+vec2(1u,0u)),f.x),
        mix(deposit_node(i+vec2(0u,1u)),deposit_node(i+vec2(1u,1u)),f.x),f.y);
}
