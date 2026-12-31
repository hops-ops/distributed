fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}

// Hash the individual stars on a stereographic grid. No seams or
// drifting screen space speckles as a pilot banks or looks around.
fn starlight(d:vec3<f32>)->vec3<f32>{
    let grid=d.xz*(134./(1.+d.y));
    let cell=floor(grid);
    let b=spark(cell);
    let point=.18+.64*vec2(spark(cell+7.),spark(cell-113.));
    let q=fract(grid)-point;
    let star=exp(-dot(q,q)*106.)*smoothstep(.936,1.,b);
    let hue=mix(vec3(.466,.651,.85),vec3(.923,.733,.593),spark(cell+29.));
    return hue*star*smoothstep(.093,.54,d.y);
}

fn moonlight(ray:vec3<f32>,angle:f32)->vec3<f32>{
    // Reconstruct a sphere inside the lit disc and shade the terminator.
    let r=angle/.017;
    let halo=vec3(.178,.26,.41)*(.0008/(.0011+angle*angle));
    if r>1.13 {return halo;}
    let n=(ray-SUN)/.017-SUN*sqrt(max(0.,1.-r*r));
    let sun=max(0.,dot(n,vec3(-.884,-.023,-.467)));
    let maria=billow(n.xy*3.32+vec2(n.z*.74));
    let body=vec3(.851,.909,1.)*(.192+1.07*sqrt(sun))*(.697+.52*maria);
    return halo+body*(1.-smoothstep(.938,1.083,r));
}

// Integrate optical thickness from the viewer up through the cumulus.
// Ray offsets, the sun path and the shadow on the ground are all in metres.
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let d=normalize(s.position-u.camera.xyz);
    let mu=clamp(dot(SUN,d),0.,1.);
    let h=max(.038,d.y);
    let wind=vec2(-.00451,.00191)*clockTime();
    let high=(d.xz*vec2(1.64,6.81))/(h+.135)+wind;
    let hair=billow(high+billow(high*.59));
    let cirrus=smoothstep(.456,.79,hair)*.26*smoothstep(.037,.28,h);
    let dusk=flight.light.x;
    let highLight=mix(vec3(1.,.956,.854),vec3(.473,.416,.572),dusk);
    var atm=mix(twilight(d),highLight,cirrus);
    if dusk>0. && d.y>.093 {atm+=starlight(d)*dusk*(1.-cirrus);}
    let grain=spark(s.clip.xy)-.5;
    var see=1.;
    var clouds=vec3(0.);
    if d.y>.052 {
        let ray=d.xz/h;
        let eye=u.camera.xz+ray*(790.-u.camera.y);
        let through=ray*20.;
        let jitter=grain*.287;
        let glow=pow(mu,7.1);
        let grazing=pow(mu,59.);
        let scatter=vec3(.38,.489,.627);
        for(var i=0u;i<24u;i++){
            let row=f32(i);
            let at=eye+through*(row+jitter);
            let cell=cloudLayer(at,i);
            if cell.x>.004 {
                let y=(row+.5)/24.;
                let optical=cell.x*(.497/max(.198,h));
                let opacity=1.-exp(-optical);
                let edge=cell.y*(1.-cell.x*.61);
                let occlusion=.55+.59*cell.z+.34*y;
                let blue=scatter*occlusion;
                let energy=.456*cell.y+.303*cell.z+.16*y;
                let rim=(.162+.388*glow+.43*grazing)*edge;
                let mist=blue+vec3(1.,.862,.621)*(energy+rim);
                let backlit=mist*(.891+.169*glow);
                clouds+=min(backlit,vec3(1.14,1.083,1.034))*see*opacity;
                see*=1.-opacity;
                if see<.005 {break;}
            }
        }
    }
    let fade=smoothstep(.063,.286,h);
    if dusk>0. {
        let rim=clamp(-d.x*.84+.16,0.,1.)*exp(-.79*h);
        let silver=vec3(.172,.243,.417)+vec3(.465,.061,.009)*rim;
        let under=vec3(.065,.078,.115)*(1.-see);
        clouds=mix(clouds,clouds*silver+under,dusk);
    }
    var rgb=mix(atm,clouds+see*atm,fade);
    let crest=max(0.,max(rgb.r,rgb.g)-.862);
    rgb=rgb/(1.+.41*crest);
    let angle=length(d-SUN);
    let disc=stripe(angle,.011,.0015);
    let corona=.0036/(.0052+angle*angle)+.234*exp(-angle*6.);
    rgb+=GOLD*(corona+disc)*(.222+.778*see)*(1.-dusk);
    if dusk>0. {rgb+=moonlight(d,angle)*dusk*see;}
    // A ragged underside and wind-sheared virga mark the two showers
    // from outside, including from the ground at Kestrel.
    let basePoint=u.camera.xz+d.xz*((779.-u.camera.y)/max(h,.104));
    let cover=rainAt(basePoint*vec2(1.,-1.))*smoothstep(.123,.28,d.y);
    let column=rainDepth(d,7600.);
    if cover>0. || column>0. {
        let shaft=vec2(dot(d.xz,vec2(.74,-.61)),d.y-.19*d.x)*vec2(102.,7.);
        let veilNoise=billow(shaft+vec2(.17,.91)*clockTime());
        let grey=rainLight(mu);
        let deck=grey*(.464+.41*hair+.226*see);
        rgb=mix(rgb,deck,1.-pow(1.-cover,3.));
        let scattering=1.-exp(-column*(.00109+.00134*veilNoise));
        let shafts=grey*(.89+.155*veilNoise+.06*hair);
        rgb=mix(rgb,shafts,scattering);
    }
    return vec4(rgb+grain*.01,1.);
}
