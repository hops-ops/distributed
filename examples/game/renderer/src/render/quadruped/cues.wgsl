// The same three strips make a protective band, a fan of rake marks
// or two dusty crests and a smaller rim at the point of impact.
fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{
    let info=u.custom[0];
    let lane=floor(uv.y*.5);
    let v=uv.y-2.*lane;
    let t=uv.x;
    let f=clamp(info.y,0.,1.);
    let arc=t*6.2831853;
    if info.x==4. {
        // Keep the top of the ward above a tall meadow. One wide
        // cylindrical surface carries the shields, with two orbiting rims.
        let rise=smoothstep(0.,.42,f);
        let phase=arc+info.z*select(.26,-.35,lane==2.);
        let spin=vec2(cos(phase),sin(phase));
        let swell=sin(3.14159*rise);
        let r=.42+.27*rise+.067*swell+lane*.012;
        let sway=.058*sin(2.*arc+info.z*2.4+lane*2.2);
        let upper=select(.11,.95,lane==2.);
        let y=select(.12+v,upper+sway+.084*v,lane>.5);
        let h=.055+y*(.36+.64*rise+.096*swell);
        return vec3(spin.x*r,h,spin.y*r);
    }
    if info.x==6. {
        let reach=select(1.28,2.,info.w>=2.);
        let ripple=.057*sin(arc*8.+lane)+.031*sin(arc*13.+1.);
        let r=.12+(reach-.12)*(1.-(1.-f)*(1.-f))*(1.-.146*lane)
              +ripple+v*.12;
        let h=.035+.18*v*lane+.11*sin(3.14159*f)+.53*ripple;
        return vec3(cos(arc)*r,h,sin(arc)*r);
    }
    if info.x==1. {
        let animal=u.custom[1].y;
        let rise=u.custom[1].x;
        let bend=sin(t*3.14159);
        if animal==3. {
            // Bite. Two arcs sweep inwards along the jaw. Curve the ends
            // back so the snap reads in profile and around a bulky target.
            let side=select(1.,-1.,lane==1.);
            let close=1.-smoothstep(0.,.39,f);
            let across=t-.5;
            let nip=(.168*close+.065)*bend;
            let tip=-.312+.41*bend+.056*f;
            let lip=.586*rise+side*(nip+.051*v*bend);
            if lane==2. {
                return vec3(-.138+(.177+.06*v)*bend,.586*rise+across*(.18+.26*f),.139*bend);
            }
            return vec3(tip+.031*bend*v,lip,.82*across);
        }
        if animal==5. {
            // Headbutt. A short broken ripple expands from the forehead.
            let r=.204+f*.512+.063*v+.072*lane;
            let wave=.069*(lane-1.)+.068*sin(arc*2.+lane);
            return vec3(.11-r*.79-.051*v+wave,.364*rise+sin(arc)*r*.83,cos(arc)*r);
        }
        // Rake. Three cuts start at the reaching paw and follow it down.
        let travel=smoothstep(.0,.42,f);
        let stroke=.46+.54*travel;
        let along=t*stroke;
        let width=v*bend*(.026-.01*travel);
        let cut=(.633-.456*along+.087*lane)*rise;
        let across=.034+.336*sin(3.14159*along)+.04*travel-.062*lane;
        return vec3(-.118+.211*along+.046*lane+width,cut-.061*travel+width,
            across+width);
    }
    let spread=(t-.5)*.578;
    let bend=sin(t*3.14159);
    let y=u.custom[1].x*.53+(.5-t)*.48+.079*lane-.16*f;
    return vec3(.26*bend+.18*f-.016,y+v*.048*bend,spread+.068*(lane-1.));
}

fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let info=u.custom[0];
    let lane=floor(s.uv.y*.5);
    let v=clamp(s.uv.y-2.*lane,0.,1.);
    let t=s.uv.x;
    let f=clamp(info.y,0.,1.);
    let rim=1.-smoothstep(.012,.095,min(v,1.-v));
    if info.x==4. {
        let pulse=.5+.5*cos(18.84956*t+info.z*2.2);
        let bright=vec3(.72,.965,1.);
        let azure=vec3(.08,.56,1.);
        if lane>.5 {
            let edge=1.-smoothstep(.0,.19,abs(v-.48));
            let light=.63*edge+.30*exp(-abs(v-.48)*5.);
            return vec4(mix(azure,bright,edge),light*(.25+.67*pulse));
        }
        // Five small kite shields. Round the shoulders and taper each
        // panel to a point without hiding the character's pose.
        let dx=abs(fract(t*5.+.5)-.5);
        let outer=.101+.29*smoothstep(.01,.63,v);
        let margin=min(outer-dx,min(.92-v-.22*dx,v-.13-.31*dx));
        let glass=smoothstep(-.009,.018,margin);
        let border=1.-smoothstep(.007,.032,abs(margin));
        let crest=abs(dx*1.68+abs(v-.61))-.154;
        let rune=1.-smoothstep(.007,.025,abs(crest));
        let shine=exp(-12.*abs(v-.87))+.26*exp(-8.*dx);
        let c=mix(azure,bright,max(rune,border*.84));
        let a=glass*(.064+.22*shine)+.46*border+.74*rune;
        return vec4(c,min(.93,a)*(.66+.34*pulse));
    }
    let fade=1.-smoothstep(.29,1.,f);
    if info.x==6. {
        let dust=.61+.24*sin(62.83185*t+4.7*lane)+.15*cos(169.65*t);
        let glow=exp(-v*5.2);
        let color=mix(vec3(.8,.52,.18),vec3(1.,.98,.69),glow+.08*lane);
        return vec4(color,dust*fade*(.41*glow+.44*(1.-v))*(1.-.21*lane));
    }
    if info.x==1. {
        let pet=u.custom[1].y;
        let vanish=1.-smoothstep(.17,.71,f);
        let core=1.-smoothstep(.18,.52,abs(v-.5));
        if pet==5. {
            let broken=smoothstep(-.73,.44,cos(t*37.699+lane*2.84+sin(t*25.133)));
            let dust=mix(vec3(.64,.32,.089),vec3(1.,.935,.61),core);
            return vec4(dust,vanish*broken*(.27+.73*core)*(1.-.21*lane));
        }
        let tip=1.-smoothstep(.32,.494,abs(t-.5));
        let hue=select(vec3(1.,.226,.021),vec3(.021,.48,1.),pet==3.);
        let light=mix(hue,vec3(1.2,1.11,1.),core*core);
        return vec4(light,vanish*tip*(.28+.604*core));
    }
    let cut=1.-smoothstep(.36,.49,abs(t-.5));
    let core=1.-smoothstep(.025,.41,abs(v-.61));
    let light=mix(vec3(1.,.37,.11),vec3(1.,.98,.88),core);
    return vec4(light,fade*cut*(.64*core+.32*(1.-rim)));
}
