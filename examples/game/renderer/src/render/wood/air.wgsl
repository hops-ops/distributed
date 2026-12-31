// The air under the crowns. Mist takes the light of the sun wherever the
// leaves let it through, which the shadow map knows for any point in the air.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    return pane(uv);
}
// Metres to the top of the mist.
const CROWNS=12.;
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let at=vec2(s.uv.x*.5+.5,1.-s.uv.y);
    let place=camera_right()*s.uv.x/u.projection[0].x+camera_up()*(2.*s.uv.y-1.)/u.projection[1].y+camera_forward();
    let ray=normalize(place);
    // Nothing hangs above the crowns.
    let over=(CROWNS-u.camera.y)/ray.y;
    let above=u.camera.y>CROWNS;
    if above && over<0. {discard;}
    let near=select(0.,over,above);
    let far=min(min(viewport_read_depth(at)*length(place),64.),select(64.,over,!above && over>0.));
    if far<=near {discard;}
    let toward=max(dot(ray,climate.sun.xyz),0.);
    let day=climate.sun.w;
    // What comes through leaves is green. In winter, the last quarter, there are none.
    let leaves=select(1.,0.,climate.optics.z>=.75);
    let sky=mix(vec3(.016,.030,.052),mix(vec3(.155,.166,.176),vec3(.115,.185,.120),leaves),day)*(.5+.5*luminance(climate.haze.rgb)/.4);
    let beam=(climate.solar.w*climate.solar.rgb*vec3(1.,.92,.62)*1.5+(1.-day)*climate.optics.w*vec3(.30,.46,.75))
        *(.62+1.9*pow(toward,5.));
    let jitter=fract(52.9829189*fract(dot(s.clip.xy,vec2(.06711056,.00583715))));
    var light=vec3(0.);
    var shafts=vec3(0.);
    var clear_=1.;
    var before=near;
    let steps=floor(clamp((far-near)*.5,5.,18.));
    for(var i=0.;i<steps;i+=1.){
        // Closer steps near the eye.
        let k=(i+jitter)/steps;
        let t=near+(far-near)*k*(.45+.55*k);
        let step_=t-before;
        before=t;
        let p=u.camera.xyz+ray*t;
        let within=wooded(p);
        if within<=0. {continue;}
        let low=exp(-max(p.y,0.)*.16);
        let drift=veil_noise(p.xz*.16+vec2(climate.field.x*.05,p.y*.3))+.25;
        let mist=within*step_*(.35+.9*drift);
        shafts+=clear_*mist*(.020+.026*low)*smoothstep(.5,3.,t)*sunbeam(p)*beam;
        // Nothing close by is hidden.
        let veil=1.-exp(-mist*(.004+.022*low)*smoothstep(3.,22.,t));
        light+=clear_*veil*sky;
        clear_*=1.-veil;
    }
    let cover=1.-clear_;
    if cinematic() {return vec4(light+.62*shafts,cover);}
    let c=light/max(cover,.0001);
    let veil=select(12.92*c,1.055*pow(c,vec3(1./2.4))-.055,c>vec3(.0031308));
    // The veil covers and the shafts add, on what is already encoded.
    return vec4(veil*cover+.62*shafts/(1.+shafts),cover);
}
fn luminance(c:vec3<f32>)->f32{return dot(c,vec3(.2126,.7152,.0722));}
