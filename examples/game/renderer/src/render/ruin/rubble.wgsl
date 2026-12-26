// What was laid by eye: rough stones, the mortar between them, and old timber.
// A corner carries how near an edge it is.
fn rubble(built:vec3<f32>,kind:i32,near_edge:f32,tone:f32,up:f32,fresh:f32,away:f32,grit:f32,damp:f32)->Finish{
    let close=1.-smoothstep(12.,34.,away);
    var rough=.9;
    var tilt=vec3(0.);
    var color=vec3(0.);
    var relief=0.;
    if kind==2 {
        // Lime with coarse sand in it, washed out here and there.
        let sand=stone_noise(built,2300.);
        color=mix(vec3(.330,.300,.255),vec3(.500,.465,.400),.45*damp+.35*sand+.20*tone);
        color*=.80+.40*sand*close;
        relief=.010*grit+.006*sand*close;
        rough=.96;
    } else if kind==3 {
        let wood=oak(built,tone,fresh,away);
        color=wood.rgb*(1.-.22*smoothstep(.30,.75,near_edge*2.)*(1.-fresh));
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
        let edge=near_edge*2.;
        relief-=.016*smoothstep(.35,1.,edge+.25*(stone_noise(built,700.)-.5))*(1.-fresh);
        color*=1.-.30*smoothstep(.45,1.05,edge)*(1.-fresh);
        // The inside of a stone is clean, and glitters where grains broke.
        let grain=stone_noise(built,1300.);
        let inside=select(vec3(.560,.545,.530),vec3(.640,.480,.335),kind==1)*(.74+.44*grain+.16*tone);
        color=mix(color,inside,.85*fresh);
        relief+=fresh*(.020*stone_noise(built,420.)+.010*grain)*close;
        rough=mix(rough,.90,fresh);
    }
    if kind!=3 {
        // The maps have one level, and stay on a stone after it cracks or falls.
        let uv=built.xy*.55+built.zz*.18;
        let map=textureSampleLevel(s6k_atlas,s6k_atlas_smp,uv,12,0.);
        let bump=textureSampleLevel(s6k_atlas,s6k_atlas_smp,uv,13,0.);
        let dressed=mix(s6k_srgb(map.rgb),color,.22);
        let on=u.custom[0].x;
        color=mix(color,dressed*(.78+.22*bump.b),.86*(1.-.35*fresh)*on);
        rough=mix(rough,clamp(map.a,.34,.94),.8*on);
        tilt+=vec3(bump.xy*2.-1.,0.)*.7*on;
    }
    return Finish(color,relief,tilt,rough,0.);
}
fn s6k_srgb(c:vec3<f32>)->vec3<f32>{
    let lo=c/12.92;
    let hi=pow((c+vec3(.055))/1.055,vec3(2.4));
    return select(hi,lo,c<=vec3(.04045));
}
