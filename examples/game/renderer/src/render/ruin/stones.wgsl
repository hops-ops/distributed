// Dressed stones, the mortar between them, and oak. The pattern belongs to the
// place where a piece was built, so it stays on it when it falls. The colour of
// a corner holds a number of the piece, how near an edge it is, how much its
// built face looks up or -1 inside of a house, and how fresh it broke.
@group(1) @binding(1) var s6k_atlas:texture_2d_array<f32>;
@group(1) @binding(2) var s6k_atlas_smp:sampler;
var<private> face:vec3<f32>;
var<private> rough:f32;
var<private> s6k_wall_tilt:vec3<f32>;
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
// Oak, `q.x` along its grain: colour, and how high it stands. A trunk is made of
// rings around its heart, and what one sees of a timber is a cut through them.
fn oak(q:vec3<f32>,tone:f32,fresh:f32,away:f32)->vec4<f32>{
    let near=1.-smoothstep(2.5,7.,away);
    let mid=1.-smoothstep(9.,26.,away);
    // Each came out of another part of its trunk.
    let heart=vec2(fract(tone*31.7)-.5,fract(tone*17.3)-.5)*.34;
    let sway=vec2(stone_noise(vec3(q.x*.45,tone*40.,3.),60.),stone_noise(vec3(q.x*.45,9.,tone*40.),60.))-.5;
    let r=length(q.yz-heart-.05*sway)+.010*stone_noise(vec3(q.x*.5,q.yz)+tone*7.,420.);
    let ring=fract(r*62.);
    let late=smoothstep(.45,.95,ring)*(1.-smoothstep(.95,1.,ring));
    // Fibres and the checks that opened when it dried.
    let line=vec3(q.x*.030,q.yz);
    let fibre=stone_noise(line+tone*3.,5200.);
    let streak=stone_noise(vec3(q.x*.10,q.yz)+tone*5.,900.);
    let check=smoothstep(.77,.90,stone_noise(vec3(q.x*.050,q.yz)+tone*11.,1500.))*(1.-fresh);
    let warm=mix(vec3(.245,.150,.082),vec3(.360,.235,.130),fract(tone*5.3));
    // Rain and sun turn it grey.
    let grey=mix(vec3(.215,.195,.170),vec3(.345,.320,.285),fract(tone*9.1));
    let worn=clamp(.34+.55*streak+.35*(fract(tone*3.9)-.5),0.,1.);
    var color=mix(warm,grey,worn*.82);
    color=mix(color,vec3(.560,.385,.215)*(.82+.30*fibre),.88*fresh);
    color*=1.-.30*late*mix(.25,1.,near)*mid;
    color*=.80+.24*fibre*near+.26*streak;
    color*=1.-.72*check*mid;
    let relief=(.0022*late+.0016*fibre)*near-.007*check*mid+.010*fresh*stone_noise(vec3(q.x*.12,q.yz),2400.)*mid;
    return vec4(color,relief);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let built=vec3(s.uv.x,s.uv.y,s.uv1.x);
    let kind=i32(round(s.uv1.y));
    let tone=s.color.r; let up=max(s.color.b,0.);
    let away=length(s.view_position);
    let close=1.-smoothstep(12.,34.,away);
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    let v=s.view_position;
    // Whoever is in the house sees its room, and not only a hole in its roof.
    let hero=indoors(vec3(climate.wonder.z,climate.house[1].x-1.,climate.wonder.w));
    let room=hero*(1.-smoothstep(2.7,3.4,length(v.xy)))*smoothstep(.2,1.1,climate.edge.z+v.z)*step(.25,climate.edge.z);
    // What one stands on stays.
    let floor=indoors(s.position)*(1.-smoothstep(.02,.10,s.position.y-climate.house[1].z));
    if dither<max(room,sight_mask(vec2(0.),0.,v))*(1.-step(.01,floor)) {discard;}
    let grit=stone_grit(built,away);
    let damp=stone_noise(built,60.);
    let settled=deposition(s.position);
    // A break is only as fresh as the noise lets it be near its rim.
    let fresh=smoothstep(.30,.62,s.color.a+.35*(stone_noise(built,900.)-.5));
    var color=vec3(0.);
    var relief=0.;
    var tilt=vec3(0.);
    if kind==2 {
        // Lime with coarse sand in it, washed out here and there.
        let sand=stone_noise(built,2300.);
        color=mix(vec3(.330,.300,.255),vec3(.500,.465,.400),.45*damp+.35*sand+.20*tone);
        color*=.80+.40*sand*close;
        relief=.010*grit+.006*sand*close;
        rough=.96;
    } else if kind==3 {
        let wood=oak(built,tone,fresh,away);
        color=wood.rgb*(1.-.22*smoothstep(.30,.75,s.color.g*2.)*(1.-fresh));
        relief=wood.a;
        rough=.84;
    } else {
        // Every stone came from another part of the quarry. A mason picks
        // granite with a fine grain.
        let fine=select(2.1,1.3,kind==1);
        let q=built*fine+vec3(tone*17.,fract(tone*7.3)*9.,fract(tone*3.7)*23.);
        let rock=bedrock(q,vec2(f32(kind),0.),vec3(0.,up*.8,0.),away*fine,0.);
        var own=vec3(.46,.44,.42)*mix(.80,1.22,fract(tone*5.1));
        if kind==1 {
            // From honey over buff to a warm grey, and now and then a red one.
            own=mix(vec3(.560,.430,.285),vec3(.600,.525,.410),fract(tone*5.1));
            own=mix(own,vec3(.450,.415,.365),step(.72,fract(tone*9.7)));
            own=mix(own,vec3(.505,.345,.255),step(.88,fract(tone*13.3)));
        }
        let grey=dot(rock.color,vec3(.2126,.7152,.0722));
        color=mix(own*(.42+1.25*grey),rock.color,select(.38,.22,kind==1));
        relief=rock.relief*.32;
        rough=rock.rough;
        tilt=rock.tilt*.35*close;
        // Marks of the chisel, slanting the way the mason stood. Weather has
        // taken most of them.
        let lean=mix(-1.,1.,step(.5,fract(tone*11.7)));
        let along=built.x+built.z+lean*(.5+tone)*built.y+.030*stone_noise(built,260.);
        let near=1.-smoothstep(3.,8.,away);
        let left=smoothstep(.46,.70,stone_noise(built+tone*5.,150.))*step(.45,fract(tone*2.9));
        relief+=.0022*(abs(fract(along*21.)-.5)*2.)*near*(1.-fresh)*left;
        // Its edges have worn round, and dirt sits along the joints.
        let edge=s.color.g*2.;
        relief-=.016*smoothstep(.35,1.,edge+.25*(stone_noise(built,700.)-.5))*(1.-fresh);
        color*=1.-.30*smoothstep(.45,1.05,edge)*(1.-fresh);
        // The inside of a stone is clean, and glitters where grains broke.
        let grain=stone_noise(built,1300.);
        let inside=select(vec3(.560,.545,.530),vec3(.640,.480,.335),kind==1)*(.74+.44*grain+.16*tone);
        color=mix(color,inside,.85*fresh);
        relief+=fresh*(.020*stone_noise(built,420.)+.010*grain)*close;
        rough=mix(rough,.90,fresh);
    }
    // Moss keeps to the damp foot of the wall and to ledges.
    let foot=select(exp(-1.5*max(s.uv.y-climate.ground.w,0.)),0.,kind==3);
    let moss=smoothstep(.56,.74,.62*damp+.22*foot+.26*up+.16*grit+.10*s.color.g)*(1.-fresh)*smoothstep(-.6,0.,s.color.b);
    color=mix(color,mix(vec3(.060,.085,.022),vec3(.165,.215,.062),stone_noise(built,1500.)),.82*moss);
    relief+=.012*moss*close;
    rough=mix(rough,.95,moss);
    color*=1.-.38*settled.y;
    rough=mix(rough,.42,.75*settled.y);
    var n=normalize(normalize(s.normal)+(u.view*vec4(tilt,0.)).xyz);
    s6k_wall_tilt=vec3(0.);
    // Built-space UVs stay glued to a stone after it cracks or falls.
    // Sample in uniform control flow; the enable flag only mixes.
    let uv=built.xy*.55+built.zz*.18;
    let alb=textureSample(s6k_atlas,s6k_atlas_smp,uv,12);
    let nrm=textureSample(s6k_atlas,s6k_atlas_smp,uv,13);
    let dressed=mix(s6k_srgb(alb.rgb),color,.22);
    // The atlas supplies quarried stone. Preserve the beam grain, broken
    // oak and pale mortar of the destructible cottage.
    let on=select(0.,u.custom[0].x,kind==0 || kind==1);
    color=mix(color,dressed*(.78+.22*nrm.b),.86*(1.-.35*fresh)*on);
    rough=mix(rough,clamp(alb.a,.34,.94),.8*on);
    s6k_wall_tilt=vec3(nrm.xy*2.-1.,0.)*on;
    n=normalize(n+(u.view*vec4(s6k_wall_tilt,0.)).xyz*.7);
    face=stone_face(n,s.view_position,relief,1.);
    let snow=settled.x*smoothstep(.35,.80,s.local_normal.y+.12*grit);
    rough=mix(rough,.80,snow);
    return vec4(mix(color,vec3(.79,.87,.95),.94*snow),1.);
}
fn s6k_srgb(c:vec3<f32>)->vec3<f32>{
    let lo=c/12.92;
    let hi=pow((c+vec3(.055))/1.055,vec3(2.4));
    return select(hi,lo,c<=vec3(.04045));
}
fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
    var result=input;
    result.metalness=0.;
    result.normal=face*select(-1.,1.,dot(s.normal,input.normal)>=0.);
    result.roughness=rough;
    return without_sky(s,result,.6);
}
