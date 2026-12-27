// All there is to see in the sky along a ray: the air, the clouds and the
// mountains. The dome draws it, water mirrors it and the fallen star bends it.
// The caller binds sky_pages (clouds.rs). Climate holds offsets into it instead
// of textures of one camera, so all of them see the same clouds.
// Light is linear in here. `shown` is how the frame keeps it.
fn shown(light:vec3<f32>)->vec3<f32> {return sqrt(light/(1.+.4*light));}
fn linear(color:vec3<f32>)->vec3<f32> {let c=color*color; return c/(1.-min(.4*c,vec3(.9)));}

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
fn horizon(ray:vec3<f32>)->vec3<f32> {return linear(hazy(ray));}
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
    let dust=mix(.85,.52,climate.sun.w)*exp(-y*mix(4.4,6.,climate.sun.w))+.15*exp(-y*40.);
    return mix(clear,horizon(ray),1.-(1.-dust)*(1.-climate.glow.w))+ember(vec3(ray.x,y,ray.z))*(1.-climate.glow.w);
}

fn cloud_texel(i:vec2<i32>,base:u32)->vec4<f32> {
    let address=clamp(i.y,0,CLOUD_SIZE.y-1)*CLOUD_SIZE.x+(i.x+CLOUD_SIZE.x)%CLOUD_SIZE.x;
    let texel=unpack4x8unorm(sky_pages[base+u32(address)]);
    return vec4(texel.rgb*texel.a,texel.a);
}
fn cloud_page(i:vec2<i32>,f:vec2<f32>,base:u32)->vec4<f32> {
    return mix(mix(cloud_texel(i,base),cloud_texel(i+vec2(1,0),base),f.x),
        mix(cloud_texel(i+vec2(0,1),base),cloud_texel(i+vec2(1,1),base),f.x),f.y);
}
// How much of the sun and of the sky reaches the cloud, how thin it is, and
// how much it hides.
fn cloud_sample(ray:vec3<f32>)->vec4<f32> {
    let p=vec2((atan2(ray.x,-ray.z)*.159154943+.5),sqrt(asin(clamp(ray.y,0.,1.))*.636619772))*vec2<f32>(CLOUD_SIZE)-.5;
    let i=vec2<i32>(floor(p));
    let f=fract(p);
    let field=mix(cloud_page(i,f,u32(climate.dome.x)),cloud_page(i,f,u32(climate.dome.y)),climate.dome.z);
    return vec4(field.rgb/max(field.a,.001),field.a);
}
fn cloudy(ray:vec3<f32>,behind:vec3<f32>)->vec3<f32> {
    if ray.y<=.001 {return behind;}
    let field=cloud_sample(ray);
    if field.a<.004 {return behind;}
    let sun=climate.sun.xyz;
    let mu=max(0.,dot(sun,ray));
    let storm=climate.air.z;
    // They still catch the sun when it has set for the ground.
    let beam=climate.solar.rgb*smoothstep(-.075,.09,sun.y)*(1.-.6*storm)*(1.-.6*climate.field.z);
    let edge=field.b*(.9*pow(mu,9.)+2.4*pow(mu,90.));
    var light=beam*(2.5*field.r*(1.+.35*pow(mu,5.))+edge);
    // A closed deck is lit from above: much gets through where it is thin and
    // high, little where it is thick and hangs low.
    light+=climate.gain.w*mix(vec3(.55,.80,1.55),mix(vec3(.92,.98,1.08),vec3(.80,.96,1.16),storm),climate.sun.w)
        *mix(.42+.62*field.g,.13+1.75*field.g*field.g+2.2*field.r*field.r,smoothstep(.6,.9,climate.air.x))*(1.-.25*storm);
    light+=vec3(.030,.042,.066)*climate.optics.w*(.3+field.r+field.g+4.*pow(max(0.,dot(ray,climate.moon.xyz)),21.)*field.b);
    let lamp=max(0.,dot(ray,climate.strike.xyz));
    light+=vec3(.64,.79,1.)*climate.optics.x*(.21+1.83*pow(lamp,16.));
    // The far ones stand behind as much air as the mountains, those overhead
    // above most of the rain.
    let away=1./(ray.y+.012);
    let through=exp(-away*(vec3(.034,.043,.056)+.1*murk()*(1.+.09*away*away)));
    return mix(behind,light*through+horizon(ray)*(1.-through),field.a);
}
