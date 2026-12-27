fn strand_hash(q:vec2<f32>)->f32 {
    var a=fract(q.xyx*vec3(.1031,.103,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
fn comb(q:vec2<f32>)->f32 {
    let cell=floor(q);
    let t=smoothstep(vec2(0.),vec2(1.),fract(q));
    return mix(mix(strand_hash(cell),strand_hash(cell+vec2(1.,0.)),t.x),
               mix(strand_hash(cell+vec2(0.,1.)),strand_hash(cell+vec2(1.)),t.x),t.y)-.5;
}

fn has_coat(j:i32)->bool {
    if j>=14 && j<=17 && u.custom[0].x==5. {return false;}
    return j<4 || j==6 || j==7 || (j>=10 && j<=17) || j==21;
}
var<private> fur:f32;
var<private> fibre_height:f32;
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let part=round(s.uv.x);
    let around=(s.uv.x-part)*1.25;
    let lengthwise=s.uv.y;
    let width=fwidth(around);
    let fibre=around+.0023*sin(17.*lengthwise+31.*around)+.0016*sin(49.*lengthwise+16.*around);
    let distance=length(s.view_position);
    let dither=fract(52.9829189*fract(dot(floor(s.clip.xy),vec2(.06711056,.00583715))));
    if smoothstep(.26,.65,distance)<=dither {discard;}
    fur=0.;
    if has_coat(i32(part)) && distance<11. {
        let fine=vec2(fibre*541.,lengthwise*39.);
        let groups=vec2(fibre*246.,lengthwise*24.);
        let locks=vec2(around*112.,lengthwise*13.);
        fur=comb(fine)*.77*(1.-smoothstep(.001,.006,width))+
            comb(groups)*.42*(1.-smoothstep(.004,.014,width))+
            comb(locks)*.29*(1.-smoothstep(.018,.046,width));
        fur*=1.-smoothstep(7.,11.,distance);
    }
    // Tips catch light over a darker undercoat. Keep the displacement
    // in metres so it filters away with the comb at distance.
    fibre_height=fur*.00123;
    if part==5. && distance<4. {
        // Fine pores break up the wet reflection across the nose leather.
        let leather=comb(vec2(around*90., lengthwise*45.))*(1.-smoothstep(.006,.023,width));
        fibre_height=leather*.00017;
        return vec4(base.rgb*(1.+leather*.36),base.a);
    }
    if part==4. && distance<4. {
        let radial=vec2(around*2.+.19,lengthwise*2.-1.);
        let iris=atan2(radial.y,radial.x);
        let spokes=comb(vec2(iris*21.,length(radial)*3.6));
        let hood=1.-.56*smoothstep(.21,.94,radial.y);
        let pigment=(1.+spokes*.39*(1.-smoothstep(.011,.049,width)))*hood;
        return vec4(base.rgb*pigment,base.a);
    }
    return vec4(base.rgb*max(.39,.96+fur),base.a);
}
