// One instanced card per visible particle or contact, sharing the exact
// world-space state from AllWeatherJS's precipitation and runoff solvers.
struct RainParticle {
    anchor: vec4<f32>, // rebased world XYZ, optical opacity
    motion: vec4<f32>, // velocity or contact slope, form tag
    shape: vec4<f32>,  // form-specific size, age and phase
};
@group(1) @binding(1) var<storage,read> precipitation: array<RainParticle>;

fn camera_right()->vec3<f32>{return vec3(u.view[0].x,u.view[1].x,u.view[2].x);}
fn camera_up()->vec3<f32>{return vec3(u.view[0].y,u.view[1].y,u.view[2].y);}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let drop=precipitation[vertex_instance_index];
    let kind=drop.motion.w;
    let anchor=drop.anchor.xyz;
    let x=uv.x;
    let y=uv.y*2.-1.;
    if kind<0.5 || (kind>4.5 && kind<5.5) {
        // The leading end is a true world-space tip. Extend the streak back
        // along its solved wind/fall direction, with a narrow tapered tail.
        let axis=drop.motion.xyz/max(length(drop.motion.xyz),0.0001);
        let view=(u.camera.xyz-anchor)/max(length(u.camera.xyz-anchor),0.0001);
        let side=cross(view,axis);
        var right=camera_right();
        if length(side)>0.001 { right=normalize(side); }
        // Wide enough to be seen from afar, and no bar close to the eye.
        let widest=min(drop.shape.y,.0012+.0016*length(u.camera.xyz-anchor));
        let width=widest*mix(0.28,1.,smoothstep(0.,0.74,uv.y));
        return anchor-axis*drop.shape.x*(1.-uv.y)+right*x*width;
    }
    if kind>1.5 && kind<3.5 {
        // Contacts follow the actual sampled surface slope. Expanding rings
        // sit on the ground or water plane, rather than facing the camera.
        var radius=drop.shape.y*(0.15+0.42*drop.shape.x);
        if kind>2.5 {radius=drop.shape.y*(0.42+0.63*drop.shape.x);}
        let horizontal=vec2(x,y)*radius;
        let rise=drop.motion.x*horizontal.x-drop.motion.y*horizontal.y;
        return anchor+vec3(horizontal.x,rise,horizontal.y);
    }
    var radius=drop.shape.x;
    if kind>3.5 && kind<5.5 {radius=drop.shape.y;}
    // One flake is a few millimetres, and a clump of them a centimetre or two.
    // Far away it still takes a pixel or two.
    else if kind<1.5 {let far=length(u.camera.xyz-anchor); radius=clamp(radius,.0034*far,.008+.0052*far);}
    let spin=drop.shape.z;
    let rotated=vec2(x*cos(spin)-y*sin(spin),x*sin(spin)+y*cos(spin));
    return anchor+(camera_right()*rotated.x+camera_up()*rotated.y)*radius;
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let drop=precipitation[s.instance_index];
    let kind=drop.motion.w;
    let uv=vec2(s.uv.x,s.uv.y*2.-1.);
    let distance=length(s.view_position);
    let radial=length(uv);
    let daylight=clamp(climate.sun.w+climate.optics.w*.45,0.12,1.);
    let flash=climate.optics.x;
    let tint=mix(vec3(.48,.62,.79),vec3(.84,.91,.98),daylight);
    let bright=tint*(.85+.23*flash)+vec3(.06,.07,.09);
    var opacity=drop.anchor.w;
    var color=bright;
    if kind<0.5 || (kind>4.5 && kind<5.5) {
        // Soft feathered cross-section, elongated transparent tail and a
        // slightly brighter, compact advancing tip. No hard line edges.
        let profile=1.-smoothstep(.10,1.,abs(uv.x));
        let fade=smoothstep(0.,.22,s.uv.y)*(1.-smoothstep(.84,1.,s.uv.y));
        let tip=smoothstep(.4,.90,s.uv.y);
        opacity*=profile*fade*(.36+.32*tip);
        color=mix(tint*.75,bright,tip);
        if kind>4.5 {opacity*=1.18;color=mix(color,vec3(.88,.96,1.),tip*.44);}
        // The closer, the faster it crosses the view, and the less one sees.
        opacity*=smoothstep(.24,.88,distance)*min(1.,.08+.15*distance)*(1.-smoothstep(18.,28.,distance));
    } else if kind<1.5 {
        // Flakes that caught on each other: a soft lump, none like the next. At
        // this distance no eye makes out the crystals.
        let turn=drop.shape.z*vec3(1.,2.3,3.1)+vec3(0.,2.1,4.4);
        var lump=exp(-7.*dot(uv,uv));
        for(var k=0;k<3;k++) {
            let q=uv-.38*vec2(cos(turn[k]),sin(turn[k]));
            lump+=.62*exp(-(11.+4.*f32(k))*dot(q,q));
        }
        opacity*=min(1.25*lump,1.)*(1.-smoothstep(.75,1.,radial))*.94;
        color=mix(tint,vec3(.96,.98,1.),.7)*(.8+.2*daylight);
        // It passes most light onward, so it is bright with the sun behind it. As it turns, its
        // faces flash. After wobble-fx, https://github.com/dxu/wobble-fx (MIT, 2026 dxu).
        let toward=dot(normalize(s.position-u.camera.xyz),climate.sun.xyz);
        let beam=climate.solar.rgb*climate.solar.w*smoothstep(0.,.06,climate.sun.y)*(1.-.85*climate.air.x);
        let own=fract(43.7*drop.shape.z);
        let turned=pow(abs(sin(climate.field.x*(1.5+4.*own)+40.*own)),30.);
        color+=beam*(.05/pow(1.52-1.44*toward,1.5)+1.2*turned*step(.6,fract(own*17.)));
        // Close to the eye it is out of focus.
        opacity*=smoothstep(.18,2.4,distance)*(1.-smoothstep(19.,29.,distance));
    } else if kind<2.5 {
        // Growing thin Fresnel ring and short-lived splash crown on the
        // real contacting plane. Wet ground carries a brighter reflection.
        let age=drop.shape.x;
        let radius=mix(.41,.81,smoothstep(0.,1.,age));
        let edge=1.-smoothstep(.025,.105,abs(radial-radius));
        let inner=(1.-smoothstep(.02,.16,abs(radial-radius*.57)))*.30*drop.shape.z;
        let sparks=pow(abs(cos(atan2(uv.y,uv.x)*6.+drop.shape.w)),12.);
        let crown=(1.-smoothstep(.14,.58,radial))*sparks*(1.-smoothstep(.06,.49,age));
        opacity*=clamp(edge*.65+inner+crown*.56,0.,1.)*(.32+.45*drop.shape.z);
        color=mix(tint,vec3(.77,.89,.94),drop.shape.z*.52);
        opacity*=1.-smoothstep(14.,23.,distance);
    } else if kind<3.5 {
        // Fresh snow impacts leave a tiny diffuse powder veil.
        opacity*=(1.-smoothstep(.08,1.,radial))*.59;
        color=vec3(.89,.96,1.)*(.77+.23*daylight);
        opacity*=1.-smoothstep(14.,23.,distance);
    } else if kind>5.5 {
        // Snow off a bough: a lump of it, or the powder, which has no edge and glows where
        // the sun stands behind it.
        let turn=drop.shape.z*vec3(1.,2.3,3.1)+vec3(0.,2.1,4.4);
        var cloud=.8*exp(-5.*dot(uv,uv));
        for(var k=0;k<3;k++) {
            let q=uv-.42*vec2(cos(turn[k]),sin(turn[k]));
            cloud+=.42*exp(-(8.+3.*f32(k))*dot(q,q));
        }
        let lump=drop.shape.y;
        opacity*=mix(min(cloud,1.),smoothstep(.34,.60,cloud),lump)*(1.-smoothstep(.75,1.,radial));
        let toward=dot(normalize(s.position-u.camera.xyz),climate.sun.xyz);
        let beam=climate.solar.rgb*climate.solar.w*smoothstep(0.,.06,climate.sun.y)*(1.-.85*climate.air.x);
        color=mix(tint,vec3(.90,.95,1.),.5)*(.07+.93*daylight)
            +beam*(.10+.16*uv.y*lump+.05*(1.-lump)/pow(1.52-1.44*toward,1.5));
        opacity*=smoothstep(.2,1.6,distance);
    } else {
        // A capillary bead on a leaf/roof: dark transmitted center and a
        // sharp sky glint, respecting its true moving surface position.
        let edge=1.-smoothstep(.76,1.,radial);
        let glint=exp(-dot(uv-vec2(-.28,.31),uv-vec2(-.28,.31))*45.);
        let rim=smoothstep(.44,.86,radial)*edge;
        color=mix(vec3(.19,.31,.37),bright,clamp(rim*.6+glint,0.,1.));
        opacity*=edge*(.32+.68*max(glint,rim));
        opacity*=1.-smoothstep(7.,17.,distance);
    }
    // The transparent atmospheric cards are drawn after the free surface.
    // Extinguish unrefracted falling streaks inside the water column while
    // retaining the small contacts on the actual interface.
    if kind<1.5 || kind>3.5 {
        opacity*=1.-smoothstep(.02,.20,climate.edge.w);
    }
    // Neither falls through a roof. Beads run off its edge.
    if kind<3.5 || kind>4.5 {
        opacity*=(1.-indoors(s.position))*(1.-sheltered(s.position));
    }
    return palette_output(vec4(color,clamp(opacity,0.,.96)));
}
