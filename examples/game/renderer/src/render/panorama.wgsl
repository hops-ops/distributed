// The caller binds cloud_pages. Climate contains page offsets, not textures
// tied to a particular camera, so reflected rays use the same cloud shapes.
const DOME_SIZE=vec2(1024,192);
fn cloud_texel(i:vec2<i32>,base:u32)->vec4<f32>{
    let address=clamp(i.y,0,DOME_SIZE.y-1)*DOME_SIZE.x+(i.x+DOME_SIZE.x)%DOME_SIZE.x;
    return unpack4x8unorm(cloud_pages[base+u32(address)]);
}
fn cloud_page(i:vec2<i32>,f:vec2<f32>,base:u32)->vec4<f32>{
    return mix(mix(cloud_texel(i,base),cloud_texel(i+vec2(1,0),base),f.x),
        mix(cloud_texel(i+vec2(0,1),base),cloud_texel(i+vec2(1,1),base),f.x),f.y);
}
fn cloud_sample(ray:vec3<f32>)->vec4<f32>{
    let p=vec2((atan2(ray.x,-ray.z)*.159154943+.5),sqrt(max(.0,ray.y)))*vec2<f32>(DOME_SIZE)-.5;
    let i=vec2<i32>(floor(p));
    let f=fract(p);
    return mix(cloud_page(i,f,u32(climate.dome.x)),cloud_page(i,f,u32(climate.dome.y)),climate.dome.z);
}
fn cloudy(ray:vec3<f32>,clear_sky:vec3<f32>)->vec3<f32>{
    if ray.y<=.001{return clear_sky;}
    let field=cloud_sample(ray);
    let shade=field.r;
    let top=field.g;
    let rain=climate.field.z;
    let storm=climate.air.z;
    let sunset=climate.air.w;
    let mu=max(0.,dot(climate.sun.xyz,ray));
    let forward=pow(mu,16.);
    let sun=mix(vec3(1.,.964,.881),vec3(1.,.588,.29),sunset);
    let rotary=smoothstep(3.5,4.,climate.dome.w);
    let bottom=mix(mix(vec3(.347,.481,.673),vec3(.433,.262,.342),sunset),vec3(.18,.27,.40),rotary*.73);
    var cloud=mix(bottom,sun,clamp(.09+.78*shade+.18*top,.0,1.));
    cloud*=1.-.41*rain-.24*storm-.22*rotary;
    let rim=.29*forward+.51*pow(mu,76.)+.45*pow(mu,410.);
    cloud+=sun*rim*(1.-rain)*(.19+shade+field.b);
    let lunar=pow(max(0.,dot(ray,climate.moon.xyz)),21.);
    let night=vec3(.056,.081,.138)+vec3(.113,.149,.208)*(top+lunar*1.33);
    cloud=mix(cloud,night,climate.moon.w);
    let lamp=max(0.,dot(ray,climate.strike.xyz));
    cloud+=vec3(.64,.79,1.)*climate.optics.x*(.21+1.83*pow(lamp,16.));
    let haze=1.-smoothstep(.025,.42,ray.y);
    cloud=mix(cloud,climate.haze.rgb,haze*.43);
    return mix(clear_sky,cloud,field.a*smoothstep(.006,.057,ray.y));
}
