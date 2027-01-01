// All there is to see in the sky along a ray: the air, the clouds and the
// mountains. The dome draws it, water mirrors it and the fallen star bends it.
// The caller binds sky_pages (clouds.rs). Climate holds offsets into it instead
// of textures of one camera, so all of them see the same clouds.
// Light is linear in here. `shown` is how the frame keeps it.

// The build script integrates Rayleigh, aerosol and ozone paths including
// multiple scattering. Warp coordinates toward twilight and the solar disc.
fn air_row(i:u32,u:vec2<f32>)->vec3<f32> {
    let a=mix(unpack4x8unorm(sky_pages[i]),unpack4x8unorm(sky_pages[i+1u]),u.x);
    let b=mix(unpack4x8unorm(sky_pages[i+40u]),unpack4x8unorm(sky_pages[i+41u]),u.x);
    return mix(a,b,u.y).rgb;
}
fn daylight(ray:vec3<f32>)->vec3<f32> {
    let sun=climate.sun.xyz;
    let az=clamp(dot(ray.xz,sun.xz)/max(.00001,length(ray.xz)*length(sun.xz)),-1.,1.);
    let uv=clamp(vec3(39.*sqrt(max(0.,ray.y)),12.+32.*sign(sun.y)*sqrt(abs(sun.y)),15.*sqrt(.5-.5*az)),vec3(0.),vec3(39.,44.,15.));
    let ijk=min(vec3<u32>(uv),vec3<u32>(38u,43u,14u));
    let f=uv-vec3<f32>(ijk);
    let i=AIR_START+ijk.x+40u*ijk.y+1800u*ijk.z;
    return mix(air_row(i,f.xy),air_row(i+1800u,f.xy),f.z);
}
// What the haze looks like in a direction, just over the horizon.
fn horizon(ray:vec3<f32>)->vec3<f32> {
    let color=hazy(ray);
    return linear(max(color,vec3(0.)));
}
// What the ozone leaves of the light after sunset, too faint for the table.
fn blue_hour(sun:f32)->vec3<f32> {
    return vec3(.011,.030,.085)*smoothstep(-.30,-.10,sun)*(1.-smoothstep(-.07,.06,sun));
}
// The dust low over the place where the sun went down glows for a while.
fn ember(ray:vec3<f32>)->vec3<f32> {
    let sun=climate.sun.xyz;
    let k=.5+.5*dot(ray.xz,sun.xz)/max(length(ray.xz)*length(sun.xz),1.e-5);
    let late=smoothstep(-.24,-.04,sun.y)*(1.-smoothstep(-.04,.10,sun.y));
    return late*k*k*k*k*vec3(1.75,.82,.12)*exp(-ray.y*6.);
}
// The clear sky, paler where one looks through more dust, or what a grey day
// makes of it.
fn air(ray:vec3<f32>)->vec3<f32> {
    let y=max(ray.y,0.);
    let c=daylight(ray); let c2=c*c;
    let clear=c2/(1.02-c2)*climate.gain.rgb
        +vec3(.0020,.0040,.0115)+vec3(.0040,.0100,.0290)*climate.optics.w+blue_hour(climate.sun.y);
    var dust=mix(.85,.52,climate.sun.w)*exp(-y*mix(4.4,6.,climate.sun.w))+.15*exp(-y*40.);
    if cinematic() {
        // Keep the exact horizon shared with the distant geometry. Above the
        // grazing layer the clear sky becomes deep, saturated and spacious.
        let low=exp(-max(climate.land.w,0.)/170.);
        dust=(.64*exp(-y*10.)+.36*exp(-y*45.))*mix(1.,low,smoothstep(0.,.12,y));
    }
    return mix(clear,horizon(ray),1.-(1.-dust)*(1.-climate.glow.w))+ember(vec3(ray.x,y,ray.z))*(1.-climate.glow.w);
}

// Spectral transmission of the photosphere through the atmosphere. Direct
// scene lighting uses the same air mass with a daylight white balance. The
// emitter itself retains the warm spectrum of the low sun.
fn solar_transmission(up:f32,altitude:f32)->vec3<f32> {
    let redness=1.-smoothstep(.37,.56,up);
    let mass=(.25+.83*redness)*exp(-max(altitude,0.)/9000.)
        /(max(up,0.)+.08+.095*(1.-smoothstep(0.,.27,up)));
    return exp(-vec3(.196,.458,1.)*mass);
}
fn solar_visibility()->f32 {
    // The moving cloud field occludes the image separately. Dense rain, fog
    // and a closed storm canopy extinguish it even between panorama updates.
    let opacity=clamp(climate.glow.w+.52*climate.field.z+.32*climate.heat.x,0.,1.);
    let clear=1.-opacity;
    return clear*clear*clear*(1.-smoothstep(.32,.78,climate.air.z))
        *(1.-smoothstep(.86,1.,climate.air.x))*smoothstep(-.009,.016,climate.sun.y);
}
// Chord radius on the unit sphere (about half a degree). The soft limb is
// only a narrow antialiasing band; the visible halo is a separate air term.
const SOLAR_RADIUS=.010;
fn solar_disc(ray:vec3<f32>)->vec3<f32> {
    let separation=length(ray-climate.sun.xyz);
    let limb=sqrt(max(0.,1.-pow(separation/SOLAR_RADIUS,2.)));
    let disc=1.-smoothstep(SOLAR_RADIUS-.0011,SOLAR_RADIUS+.0011,separation);
    return 45.*solar_transmission(climate.sun.y,climate.land.w)*disc*(.48+.52*limb)*solar_visibility()*smoothstep(0.,.001,ray.y);
}
fn solar_aureole(ray:vec3<f32>)->vec3<f32> {
    let separation=length(ray-climate.sun.xyz);
    let offset=max(0.,separation-SOLAR_RADIUS);
    let low=1.-smoothstep(.17,.54,climate.sun.y);
    let transmission=solar_transmission(climate.sun.y,climate.land.w);
    // Two scales of forward scattering: a compact aureole around the limb
    // and a broader, amber veil along the low-angle solar path.
    let halo=1.4*exp(-offset*145.)+.45*exp(-offset*20.);
    let glow=transmission*halo+vec3(1.,.39,.085)*low*1.18*exp(-separation*4.7);
    return glow*solar_visibility();
}

// How much of the sun and of the sky reaches the cloud, how thin it is, and
// how much it hides.
fn cloud_sample(ray:vec3<f32>)->vec4<f32> {
    let previous=climate.cloud_views[0];
    let current=climate.cloud_views[1];
    // Intersect the representative layer before looking from each captured
    // origin. Long grazing rays naturally have almost no apparent parallax.
    let way=ray*(previous.w/max(ray.y,.001));
    let field=mix(projected_cloud(way,previous.xyz,u32(climate.dome.x)),
        projected_cloud(way,current.xyz,u32(climate.dome.y)),climate.dome.z);
    return vec4(field.rgb/max(field.a,.001),field.a);
}
fn cloud_composite(ray:vec3<f32>,behind:vec3<f32>,disc:vec3<f32>)->vec3<f32> {
    if ray.y<=.001 {return behind+disc;}
    let field=cloud_sample(ray);
    if field.a<.004 {return behind+disc;}
    let sun=climate.sun.xyz;
    let mu=max(0.,dot(sun,ray));
    let storm=climate.air.z;
    if cinematic() {
        // Light from above and from the sides illuminates the visible volume.
        // Keep its blue-grey underside distinct from sunlit lobes, and confine
        // the silver lining to thin, illuminated edges facing the sun.
        let low=1.-smoothstep(.04,.36,sun.y);
        let beam=solar_transmission(sun.y,460.)*smoothstep(-.075,.065,sun.y)
            *(1.-.68*storm)*(1.-.70*climate.field.z);
        let direct=2.65*field.r*(.78+.38*pow(mu,7.));
        let edge=field.b*(.7*pow(mu,9.)+2.8*pow(mu,105.));
        let sky_tint=mix(vec3(.53,.72,1.08),vec3(.69,.78,.97),low);
        let deck=smoothstep(.60,.94,climate.air.x);
        let ambient=mix(.38+.70*field.g+.16*field.r,.15+1.15*field.g*field.g+.55*field.r,deck);
        var light=beam*(direct+edge)+climate.gain.w*sky_tint*ambient*(1.-.42*storm)
            +climate.gain.w*.45*climate.ground.x;
        light+=vec3(.028,.043,.076)*climate.optics.w*(.22+field.r+.7*field.g+3.*pow(max(0.,dot(ray,climate.moon.xyz)),28.)*field.b);
        let strike=max(0.,dot(ray,climate.strike.xyz));
        light+=vec3(.64,.79,1.)*climate.optics.x*(.21+1.83*pow(strike,16.));
        // Approximate the height of the visible part of the cloud from its
        // weighted volume samples. Use the same finite-path air as the land.
        let start=climate.land.w;
        let end=max(start+1.,307.+360.*field.g);
        let away=min(18000.,(end-start)/max(ray.y,.016));
        light=aerial_perspective(light,ray,away,start,end,1.);
        // The bright photosphere is extinguished more strongly than the
        // surrounding scattered air when viewed through a condensed cloud.
        let transmission=1.-field.a;
        return mix(behind,light,field.a)+disc*transmission*transmission*transmission;
    }
    // They still catch the sun when it has set for the ground.
    let beam=climate.solar.rgb*smoothstep(-.075,.09,sun.y)*(1.-.6*storm)*(1.-.6*climate.field.z);
    let edge=field.b*(.9*pow(mu,9.)+2.4*pow(mu,90.));
    var light=beam*(2.5*field.r*(1.+.35*pow(mu,5.))+edge);
    // A closed deck is lit from above: much gets through where it is thin and
    // high, little where it is thick and hangs low. Snow on the ground lights it from
    // below as well, the same everywhere.
    light+=climate.gain.w*mix(vec3(.55,.80,1.55),mix(vec3(.92,.98,1.08),vec3(.80,.96,1.16),storm),climate.sun.w)
        *mix(.42+.62*field.g,.13+1.75*field.g*field.g+2.2*field.r*field.r,smoothstep(.6,.9,climate.air.x))*(1.-.25*storm)
        +climate.gain.w*.6*climate.ground.x;
    light+=vec3(.030,.042,.066)*climate.optics.w*(.3+field.r+field.g+4.*pow(max(0.,dot(ray,climate.moon.xyz)),21.)*field.b);
    let lamp=max(0.,dot(ray,climate.strike.xyz));
    light+=vec3(.64,.79,1.)*climate.optics.x*(.21+1.83*pow(lamp,16.));
    // The far ones stand behind as much air as the mountains, those overhead
    // above most of the rain.
    let away=1./(ray.y+.012);
    let through=exp(-away*(vec3(.034,.043,.056)+.1*murk()*(1.+.09*away*away)));
    return mix(behind,light*through+horizon(ray)*(1.-through),field.a)+disc*(1.-field.a);
}
fn cloudy(ray:vec3<f32>,behind:vec3<f32>)->vec3<f32> {
    return cloud_composite(ray,behind,vec3(0.));
}
