// Dressed stones and the mortar between them. The pattern belongs to the place
// where a stone was built, so it stays on it when it falls. The colour of a
// corner holds a number of the stone, how near an edge it is, how much its
// built face looks up, and how fresh it broke.
@group(1) @binding(1) var s6k_atlas:texture_2d_array<f32>;
@group(1) @binding(2) var s6k_atlas_smp:sampler;
var<private> face:vec3<f32>;
var<private> rough:f32;
var<private> s6k_wall_tilt:vec3<f32>;
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let built=vec3(s.uv.x,s.uv.y,s.uv1.x);
    let kind=i32(round(s.uv1.y));
    let tone=s.color.r; let up=s.color.b;
    let away=length(s.view_position);
    let close=1.-smoothstep(12.,34.,away);
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    if dither<sight_mask(vec2(0.),0.,s.view_position) {discard;}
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
    let foot=exp(-1.5*max(s.uv.y-climate.ground.w,0.));
    let moss=smoothstep(.56,.74,.62*damp+.22*foot+.26*up+.16*grit+.10*s.color.g)*(1.-fresh);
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
    let on=u.custom[0].x;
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
