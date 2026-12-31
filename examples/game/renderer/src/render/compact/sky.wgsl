// Software sky. Keep the panorama's moving cloud field, sun direction,
// weather, moon and dusk colours. Distant land meets the room fade.
fn deform(p:vec3f, n:vec3f, uv:vec2f)->vec3f {return p*1200.;}
fn shade(s:VertexOut, base:vec4f)->vec4f {
    let ray=normalize(s.local_position);
    if ray.y<=0. {return vec4f(climate.land.rgb,1.);}
    let sun=climate.sun.xyz;
    let clear=1.-climate.glow.w;
    let glare=max(0.,dot(sun,ray));
    let angle=2.*(1.-glare);
    var light=air(ray);
    light+=climate.solar.rgb*clear*smoothstep(-.012,.03,sun.y)
            *(20.*(1.-smoothstep(.000034,.000082,angle))+.0021/(angle+.0004)*pow(glare,10.));
    if climate.moon.w>.01 {
        let sky=ray.xz/(1.+ray.y);
        let moon=max(0.,dot(ray,climate.moon.xyz));
        let cell=sky*150.;
        let p=fract(cell)-.5;
        let stars=smoothstep(.958,.998,sky_rand(floor(cell)))*exp(-55.*dot(p,p));
        let night=clear*climate.moon.w*smoothstep(.02,.15,ray.y);
        light+=night*vec3f(.65,.78,1.)*(stars+.24*pow(moon,420.)+smoothstep(.99982,.9999,moon));
        // A distant curtain against the night sky in the northern woods.
        let drift=climate.field.x*.033;
        let band=sky_noise(sky*vec2f(9.,3.)+drift);
        let stripe=sky_noise(sky*vec2f(90.,5.)-drift);
        let crest=ray.y-.43+.32*band;
        light+=night*climate.wonder.x*vec3f(.046,.38,.24)*stripe*exp(-21.*abs(crest));
    }
    light=cloudy(ray,light);
    let arc=(dot(-sun,ray)-.747+vec3f(.012,0.,-.012))*88.;
    light+=.28*climate.optics.y*climate.sun.w*exp(-arc*arc);
    let grain=(sky_rand(s.clip.xy)-.5)/255.;
    let color=mix(climate.land.rgb,shown(max(light,vec3f(0.))),smoothstep(0.,.018,ray.y));
    return vec4f(color+grain,1.);
}
