// All stationary airfield structures share a pipeline. Keep aircraft
// systems, panel textures and instruments out of this shading path.
// Project past the outer pane to two different depths. The mullions
// slide across the lit service desks and ceiling tubes as you walk by.
fn windowLight(p:vec3<f32>,n:vec3<f32>,view:vec3<f32>,aa:f32)->vec3<f32>{
    if abs(n.y)>.74 || aa>.32 {return vec3(0.);}
    let right=normalize(cross(vec3(0.,1.,0.),n));
    let depth=1./max(.25,dot(view,n));
    let offset=vec2(dot(view,right),view.y)*depth;
    let front=vec2(dot(p,right),p.y);
    let hall=front-offset*1.76;
    let counter=front-offset*.386;
    let lights=repeatLine(hall.x*.29);
    let ceiling=repeatLine((hall.y-.83)*.31);
    let tubes=stripe(ceiling,.015,.009+aa*.21)*stripe(lights,.33,aa*.21+.016);
    let wash=exp(-8.*ceiling);
    let sill=fract(counter.y*.31);
    let desk=1.-.847*stripe(sill-.247,.115,.03+aa);
    let frame=1.-.72*stripe(repeatLine(counter.x*.555),.027,aa*.49+.01);
    let office=spark(floor(hall*vec2(.29,.31)));
    let bulbs=mix(vec3(1.,.569,.221),vec3(.68,.786,1.),smoothstep(.48,.89,office));
    let windows=frame*desk*(.178+.387*wash+.713*tubes);
    let fade=1.-smoothstep(.087,.321,aa);
    return windows*bulbs*(.157+.843*flight.light.x)*fade;
}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    if uv.x==32. {
        let k=uv.y;
        let t=clockTime()*4.8-k*3.;
        return p+vec3(.025*sin(t*.37),.037*sin(t)-.035*k,.043*cos(t*.66))*k;
    }
    return p;
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let tag=i32(round(s.uv.x));
    let n=flightNormal(s);
    let local=s.local_position;
    let p=s.position;
    let view=normalize(u.camera.xyz-p);
    let aa=clamp(.48*length(fwidth(local)),.00023,.23);
    let shadow=sunlit(p,n)*cloudShadow(p)*ridgeLight(p).x;
    let cosine=clamp(dot(n,view),0.,1.);
    let incident=reflect(-view,n);
    let reflection=reflectSky(incident);
    let dotSun=clamp(dot(SUN,n),0.,1.);
    let glint=clamp(dot(incident,SUN),.0,1.);
    let fresnel=pow(1.-cosine,4.7);
    var rgb=s.color.rgb;
    if tag==33 {
        let frame=1.-smoothstep(.73,.99,max(abs(s.uv1.y),abs(s.uv1.x)));
        let tint=mix(vec3(.016,.034,.042),reflection*vec3(.417,.509,.594),.543+.326*fresnel+.136*frame);
        let pane=windowLight(p,n,view,aa);
        let glimmer=GOLD*pow(glint,89.)*.103*flight.light.yzw;
        return vec4(veil(tint+glimmer+pane*(1.-fresnel),p),1.);
    }
    if tag==34 {
        let tape=pow(max(0.,dot(view,SUN)),15.);
        return vec4(veil(rgb*(.89+.29*dotSun*shadow+.324*tape),p),1.);
    }
    if tag>=12 && tag<=15 {
        let pulse=beacon(flight.clock.x*5.2);
        let blink=select(1.,.34+1.54*pulse,tag==15);
        let lens=reflection*(fresnel*.57+pow(glint,48.)*.716);
        return vec4(veil(rgb*(1.16*blink+.24)+lens,p),1.);
    }
    var emission=vec3(0.);
    var gloss=.038;
    var smoothness=68.;
    if tag==29 {
        // Shop and hall walls. Windows use the measured bay count of
        // each wall. Stamp the brick courses and span the reveals in
        // metres so a change in lot width doesn't stretch the material.
        let wall=select(p.x,p.z,abs(n.x)>.57);
        let y=s.uv1.y;
        let above=y>3.02;
        let bay=s.uv1.x;
        let q=vec2((fract(bay)-.5)*2.27,fract(y/3.12)*3.12-1.55);
        let pane=select(vec2(.869,1.064),vec2(.563,.851),above);
        let edge=abs(q)-pane;
        let dist=max(edge.x,edge.y);
        let seam=vec2(wall/.358+.5*floor(y/.153),y/.153);
        let mortar=stripe(min(repeatLine(seam.x),repeatLine(seam.y)),.039,aa*4.1);
        let stone=(spark(floor(seam))-.51)*.154-.216*mortar;
        let variation=(value2(vec2(wall*.66,y*.083))-.47)*.206;
        let masonry=rgb*(.91+variation+stone*(1.-smoothstep(.02,.132,aa)));
        let sash=max(stripe(q.x,.025,aa),stripe(q.y-.247,.031,aa));
        let reveal=stripe(dist-.052,.099,aa);
        let lintel=stripe(q.y+pane.y+.09,.074,aa)*stripe(q.x,pane.x+.148,aa);
        let bayId=floor(vec2(bay+wall*.001,y/3.12));
        let blinds=spark(bayId+floor(p.xz*.02));
        let sky=reflection*vec3(.254,.349,.435);
        let inside=mix(vec3(.057,.066,.07),vec3(.474,.358,.24),
            step(.67,blinds)*smoothstep(.42,.743,blinds+q.y*.28));
        let paneLight=mix(inside,sky,.32+.57*fresnel);
        let lit=step(.387,blinds)*smoothstep(.30,.764,blinds+q.y*.246);
        let warmth=mix(vec3(1.,.562,.241),vec3(.839,.903,1.),step(.837,blinds));
        let room=lit*(1.-smoothstep(-aa,aa,dist))*(1.-.83*sash);
        emission=warmth*room*(.352+.48*blinds)*(1.-smoothstep(.31,.86,aa));
        let trim=mix(masonry,vec3(.218,.185,.153),reveal);
        let detail=mix(trim,mix(paneLight,vec3(.376,.314,.267),sash),
            1.-smoothstep(-aa,aa,dist));
        rgb=mix(masonry*.736,mix(detail,vec3(.673,.593,.487),lintel),
            1.-smoothstep(.163,.48,aa));
        gloss=mix(.121,.021,smoothstep(-aa,aa,dist));
    }
    if tag==30 {
        let horizontal=select(p.x,p.z,abs(n.x)>.6);
        let side=select(horizontal,p.z,abs(n.y)>.71);
        let close=1.-smoothstep(.035,.132,aa);
        let corrugation=cos(side*36.7)*close;
        let lap=stripe(repeatLine(side*.487),.006,aa*.487);
        let weathering=billow(vec2(side*2.17,p.y*.249));
        let rain=smoothstep(.474,.729,weathering);
        let land=select(select(0.,18.,p.x>550.),24.,p.x>1900.);
        let localY=p.y-select(land,select(9.,16.,p.x< -14000.),p.x< -7500.);
        let edge=1.-smoothstep(.25,2.,localY+.65*(weathering-.543));
        let stain=rain*edge;
        let slope=.919+.068*corrugation-.046*corrugation*corrugation-.17*lap*close;
        rgb*=slope+.119*(weathering-.45)-.261*edge;
        rgb=mix(rgb,rgb*vec3(.742,.52,.33),stain);
        gloss=.061;
    }
    if tag==9 {
        let vent=repeatLine(local.y*38.);
        rgb*=.52+smoothstep(.21,.46,vent)*.86;
    }
    if tag==10 || tag==4 {
        rgb+=(spark(floor((local.xy+local.z)*627.))-.5)*.036;
        gloss=.016;
        smoothness=24.;
    }
    if tag==5 || tag==6 {
        gloss=select(.27,.087,tag==6);
        smoothness=select(82.,45.,tag==6);
        rgb*=.74;
    }
    var result=finishCoat(p,n,view,rgb,gloss,smoothness,shadow,reflection,fresnel,glint);
    result+=emission*flight.light.x;
    if tag==31 {result*=.79+.36*value2(p.xy+vec2(p.z));}
    return vec4(veil(compress(result),p),1.);
}
