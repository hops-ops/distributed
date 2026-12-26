// Each body is authored x-forward. Its integer longitudinal UV identifies
// a member of the shoal; the other chart records fins and their hinges.
fn fish_hash(x:f32)->f32{return fract(sin(x*173.19+0.71)*43758.5453);}
fn fish_direction(v:vec2<f32>,fallback:vec2<f32>)->vec2<f32>{
    return select(fallback,v/max(length(v),.0001),length(v)>.0001);
}
fn fish_escape(centre:vec2<f32>,vertical:f32,contact:vec4<f32>,fallback:vec2<f32>)->vec2<f32>{
    if contact.w<=.0 {return vec2(0.);}
    let delta=centre-contact.xz;
    let near=1.-smoothstep(.20,contact.w,length(delta));
    let depth=1.-smoothstep(.32,.76+contact.w*.36,abs(vertical-contact.y));
    return fish_direction(delta,fallback)*near*depth*contact.w*.70;
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let school=u.custom[0];
    let motion=u.custom[1];
    let species=motion.x;
    let id=floor(uv.x);
    let phase=school.z;
    let time=school.x;
    // The measured radius includes each animal's entire body, tail and fins.
    let safe=max(.42,school.y-motion.y*.97-.025);
    // A broad meander with an analytic tangent. The fish turn gradually
    // with their leader rather than orbiting sideways in an exact circle.
    let turn=time*motion.z+phase;
    let secondary=turn*2.+phase*.71;
    let leader=vec2(cos(turn)+.13*sin(secondary),.66*sin(turn)+.07*cos(secondary))*safe*.43;
    let velocity=vec2(-sin(turn)+.26*cos(secondary),.66*cos(turn)-.14*sin(secondary));
    let forward=fish_direction(velocity,vec2(-sin(turn),cos(turn)));
    let across=vec2(-forward.y,forward.x);
    let rank=sqrt((id+.5)/max(1.,school.w));
    let member=id*2.399963+phase;
    let breathe=1.+.11*sin(time*.73+phase+id*.39);
    let loosely=select(.36,.45,species<3.5);
    let formation=rank*breathe*safe*loosely*(forward*cos(member)+across*sin(member)*.76);
    let individual=sin(time*1.18+id*1.43+phase)*.04;
    let centre=leader+formation+across*individual;
    let vertical=.09*sin(member+time*.66)+.045*sin(time*1.23+id*.91)+.06*(fish_hash(id+phase)-.5);
    let spread=fish_escape(centre,vertical,u.custom[2],across)+fish_escape(centre,vertical,u.custom[3],across);
    let escaped=centre+spread;
    let occupied=escaped*min(1.,safe/max(.001,length(escaped)));
    let alarm=smoothstep(.04,.72,length(spread));
    let escape_dir=fish_direction(spread,forward);
    let heading=fish_direction(forward+escape_dir*alarm*1.40+across*individual*2.8,forward);
    let side=vec2(-heading.y,heading.x);
    let longitudinal=fract(uv.x);
    let part=floor(uv.y);
    let flex=fract(uv.y);
    let beat=motion.w*(1.+.19*fish_hash(id+phase)+alarm*.28);
    let wave=time*beat+id*1.73-p.x/max(.06,motion.y)*3.7;
    let peduncle=pow(1.-smoothstep(.02,.58,longitudinal),1.8);
    var body=p;
    // Stroke amplitude follows body length. A tiny anthias no longer has
    // the same exaggerated absolute tail movement as a large cod.
    let amplitude=motion.y*select(.16,.20,species>1.5)*(1.+alarm*.21);
    body.z+=sin(wave)*peduncle*amplitude;
    if part==2. {
        // Paired pectoral fins sweep around their real root. Membrane tips
        // move more than the hinge and the left and right strokes differ.
        let stroke=sin(time*(motion.w*.61)+id*.71+sign(p.z)*.38);
        body.y+=stroke*flex*abs(p.z)*.42;
        body.z+=sign(p.z)*flex*abs(p.z)*(.18*stroke-.05);
        body.x-=flex*abs(p.z)*(.14+.15*stroke);
    }else if part==3. {
        body.z+=sin(wave+.7)*flex*motion.y*.021;
    }
    let roll=.09*sin(time*.81+id*.97+phase)+alarm*.05;
    let pitch=.075*sin(time*.66+member);
    let pitched=vec3(body.x*cos(pitch)-body.y*sin(pitch),body.x*sin(pitch)+body.y*cos(pitch),body.z);
    let banked=vec3(pitched.x,pitched.y*cos(roll)-pitched.z*sin(roll),pitched.y*sin(roll)+pitched.z*cos(roll));
    return vec3(occupied.x+banked.x*heading.x+banked.z*side.x,banked.y+vertical,occupied.y+banked.x*heading.y+banked.z*side.y);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let fish=u.custom[1].x;
    let id=floor(s.uv.x);let t=fract(s.uv.x);let part=floor(s.uv.y);let angle=fract(s.uv.y);
    let daylight=climate.sun.w;
    let clarity=clamp(1.-climate.air.x*.58,0.,1.);
    var c=s.color.rgb;
    if part<.5 {
        if fish<.5 {
            // Surgeonfish: dark blue saddle and paler cheek against a
            // sharply contrasting golden caudal membrane.
            let flank=smoothstep(.06,.25,abs(angle-.50));
            let saddle=smoothstep(.30,.47,t)*(1.-smoothstep(.70,.88,t))*flank;
            c=mix(c,vec3(.035,.09,.23),saddle*.82);
            let stripe=exp(-pow((abs(angle-.50)-.25)*25.,2.));
            c=mix(c,vec3(.27,.69,.79),stripe*.22);
        }else if fish<1.5 {
            let stripe=1.-smoothstep(.20,.49,abs(sin(t*33.+angle*2.4)));
            let eye_bar=smoothstep(.74,.79,t)*(1.-smoothstep(.84,.89,t));
            c=mix(c,vec3(.05,.12,.12),max(stripe*.59,eye_bar*.85));
        }else if fish<2.5 {
            let band=pow(max(0.,sin(angle*21.+t*9.)),5.);
            let line=exp(-pow((abs(angle-.50)-.25)*18.,2.));
            c=mix(c,vec3(.15,.58,.67),band*.32);
            c=mix(c,vec3(.64,.22,.24),line*.37);
        }else if fish<3.5 {
            let line=exp(-pow((abs(angle-.50)-.25)*20.,2.));
            c=mix(c,vec3(.90,.18,.37),line*.55);
        }else{
            let q=vec2(t*29.,angle*18.);
            let cell=floor(q);
            let spot=fish_hash(cell.x+cell.y*57.);
            let mark=(1.-smoothstep(.15,.39,length(fract(q)-.5)))*step(.59,spot);
            c=mix(c,vec3(.07,.16,.13),mark*.51);
            if fish>4.5{
                let stripe=exp(-pow((abs(angle-.50)-.25)*18.,2.));
                c=mix(c,vec3(.70,.32,.34),stripe*.39);
            }
        }
        // Small iridescent scales catch intermittent surface illumination.
        // This is restrained by depth and cloud, so the shoal never emits light.
        let scale=pow(max(0.,sin(t*164.+sin(angle*116.))),5.);
        let sheen=pow(max(0.,sin(angle*6.283+u.custom[0].x*.72+id*.28)),6.)*.19;
        c+=vec3(.28,.43,.49)*sheen*(.55+.45*scale)*clarity*daylight;
        let dorsal=(cos(angle*6.283)+1.)*.50;
        c*=.87+.20*dorsal;
    }
    let ray=sin(s.position.x*5.7+s.position.z*3.9+climate.ground.y*.73);
    let cross_ray=sin(s.position.z*6.4-s.position.x*3.1-climate.ground.y*.48);
    let attenuation=exp(-u.custom[4].x*.31);
    let caustic=pow(max(.0,1.-abs(ray+cross_ray)),6.)*.16*clarity*daylight*attenuation;
    let light=.30+.57*daylight*(.84+.16*attenuation)+caustic;
    let membrane=select(1.,.78+fract(s.uv.y)*.20,part>.5&&part<3.5);
    return vec4(max(vec3(.009),c*light*membrane),1.);
}
