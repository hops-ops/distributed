// A photographed skin is only a color map. Read the rest off its sRGB values:
// fine dark detail is a pit or a hair, and redder skin is smoother.
const VESPER_GRAY=vec3(.299,.587,.114);
fn vesper_photo(uv:vec2<f32>,level:f32)->vec3<f32> {
    return srgb_output(textureSampleLevel(color_map,color_sampler,uv,level).rgb);
}
// The color, with a height in w: how much brighter it is than its surroundings.
// Mip 2.5 blurs by about 2 texels. Anything broader is color, because a vein
// or a patch of hair is dark without being a groove.
fn vesper_height(uv:vec2<f32>,level:f32)->vec4<f32> {
    let color=vesper_photo(uv,level);
    return vec4(color,dot(color-vesper_photo(uv,max(level,2.5)),VESPER_GRAY));
}
// The slope along +u and +v, then the roughness. Four taps lie one texel out,
// at the mip whose texels span three quarters of a pixel. Magnified, that is
// still a whole texel, as nearer taps would see the step between two. Far
// away both mips of the height meet, so relief fades instead of shimmering.
fn vesper_skin(uv:vec2<f32>)->vec3<f32> {
    let size=vec2<f32>(textureDimensions(color_map));
    let dx=dpdx(uv)*size;
    let dy=dpdy(uv)*size;
    let reach=max(1.,.75*sqrt(max(dot(dx,dx),dot(dy,dy))));
    let level=log2(reach);
    let x=vec2(reach/size.x,0.);
    let y=vec2(0.,reach/size.y);
    let left=vesper_height(uv-x,level);
    let right=vesper_height(uv+x,level);
    let above=vesper_height(uv-y,level);
    let below=vesper_height(uv+y,level);
    // Any stronger and stubble reads as sandpaper.
    let slope=vec2(right.w-left.w,below.w-above.w)*7./reach;
    // Mip 5 blurs by about 16 texels.
    let color=.25*(left+right+above+below).rgb;
    let bright=dot(color-vesper_photo(uv,5.),VESPER_GRAY);
    let rough=.58-.9*bright-.8*max(color.r-color.g-.1,0.);
    return vec3(slope,clamp(rough,.3,.85));
}

// The imported standard material has already evaluated its normal, color
// and roughness maps. Normals and view vectors below are in view space.
fn vesper_relief(s:VertexOut,n:vec3<f32>,height:f32)->vec3<f32> {
    return vesper_tilt(s,n,vec2(dpdx(height),dpdy(height)));
}
// The same for a height that rises so many metres to the next pixel, right and down.
fn vesper_tilt(s:VertexOut,n:vec3<f32>,rise:vec2<f32>)->vec3<f32> {
    let dx=dpdx(s.view_position);
    let dy=dpdy(s.view_position);
    let a=cross(dy,n);
    let b=cross(n,dx);
    let det=dot(dx,a);
    let gradient=rise.x*a+rise.y*b;
    return normalize(n-gradient*sign(det)/max(1.e-11,abs(det)));
}

// The local sky and ground are already animated by the room clock and
// weather. Broaden the horizon reflection as the surface gets rougher.
fn vesper_horizon(ray:vec3<f32>,rough:f32)->vec3<f32> {
    let world=(transpose(u.view)*vec4(ray,0.)).xyz;
    let width=.09+.71*rough;
    let sky=smoothstep(-width,width,world.y-.053);
    let band=exp(-vesper_sq((world.y-.14)/width));
    var light=u.ambient.rgb;
    for(var i=0u;i<light_count();i++) {
        if light_type(i)==3. {
            let ground=u.light_params[i].rgb*vec3(.51,.47,.42);
            let air=u.light_color[i].rgb*(1.23-.45*max(world.y,0.));
            light+=mix(ground,air,sky)+band*air*.37;
        }
    }
    return light*.31831;
}

// Habitats reserves a directional light for lightning. Its initial
// direction and radiance are zero. Taking normalize(0) can poison the
// entire specular sum, even when multiplied by a black light.
fn vesper_key(i:u32)->bool {
    return light_type(i)==0. && any(u.light_color[i].rgb>vec3(0.));
}

// Pores, in millimetres of the skin at rest: they neither stretch with an atlas nor swim
// when the body moves. `vesper_hash4` is Dave Hoskins' hash43 (MIT). The cells and the pits
// are those of "nobody" by Ediz Ege Mercan (MIT), as in faceSkin.frag.glsl of threepipe,
// but give the slope instead of the height: see vesper/THIRD_PARTY_LICENSES.md.
fn vesper_hash4(q:vec3<f32>)->vec4<f32> {
    var p=fract(q.xyzx*vec4(.1031,.1030,.0973,.1099));
    p+=dot(p,p.wzxy+33.33);
    return fract((p.xxyz+p.yzzw)*p.zywx);
}
// Cells in space that the skin cuts through, raised between narrow grooves. The slope is
// the way up from the grooves, between the nearest middle and the next.
fn vesper_cells(p:vec3<f32>)->vec3<f32> {
    let at=floor(p);
    var first=vec4(0.,0.,0.,9.);
    var second=first;
    var tall=0.;
    for(var k=0;k<27;k++) {
        let o=vec3(f32(k%3),f32(k/3%3),f32(k/9))-1.;
        let h=vesper_hash4(at+o+512.);
        let way=o+.08+.84*h.xyz-fract(p);
        let far=dot(way,way);
        if far<first.w {second=first; first=vec4(way,far); tall=.35+.65*h.w;}
        else if far<second.w {second=vec4(way,far);}
    }
    let a=sqrt(first.w);
    let b=sqrt(second.w);
    return tall*4.*exp(-4.*(b-a))*(first.xyz/max(a,1.e-4)-second.xyz/b);
}
// Points in space, so many millimetres apart. The closer one is, the deeper its pit.
fn vesper_pits(place:vec3<f32>,apart:f32)->vec3<f32> {
    let at=floor(place/apart);
    var deepest=0.;
    var slope=vec3(0.);
    for(var k=0;k<27;k++) {
        let o=vec3(f32(k%3),f32(k/3%3),f32(k/9))-1.;
        let h=vesper_hash4(at+o+512.);
        let way=(o+h.xyz-fract(place/apart))*apart;
        let far=length(way);
        let wide=.1+.16*h.w;
        let t=clamp((far-.1)/wide,0.,1.);
        let deep=1.-t*t*(3.-2.*t);
        if deep>deepest {deepest=deep; slope=-6.*t*(1.-t)/wide*way/max(far,1.e-4);}
    }
    return slope;
}
// `much` is 1 on the smooth skin of a face. Both patterns fade before they are finer than
// two pixels, on a cheek that turns away as well as far from the eye.
fn vesper_pores(s:VertexOut,n:vec3<f32>,place:vec3<f32>,much:f32)->vec3<f32> {
    let right=dpdx(place);
    let down=dpdy(place);
    let pixel=max(length(right),length(down));
    let net=much*(1.-smoothstep(.3,.6,pixel));
    let pit=much*(1.-smoothstep(.1,.3,pixel));
    var slope=vec3(0.);
    if net>0. {slope=.08*net*vesper_cells(place/.95);}
    if pit>0. {slope+=.075*pit*vesper_pits(place,1.15);}
    return vesper_tilt(s,n,.001*vec2(dot(slope,right),dot(slope,down)));
}

// The oil on skin mirrors twice: sharply off the pores, and broadly off the skin as a
// whole. The light loop has the sharp highlight alone. Give half of it to the broad one.
fn vesper_mirror(n:vec3<f32>,l:vec3<f32>,view:vec3<f32>,h:vec3<f32>,rough:f32)->f32 {
    let nl=clamp(dot(n,l),0.,1.);
    return nl*ggx(rough*rough,nl,clamp(dot(n,view),0.,1.),clamp(dot(n,h),0.,1.));
}
// `through` is the share of the light on the other side of an ear that comes out here.
fn vesper_lamps(s:VertexOut,m:LitSurface,normal:vec3<f32>,view:vec3<f32>,through:vec3<f32>)->vec3<f32> {
    // The light loop roughens a curve that a pixel does not resolve. So do both of these.
    let bend=max(abs(dpdx(normal)),abs(dpdy(normal)));
    let sharp=min(max(m.roughness,.045)+max(bend.x,max(bend.y,bend.z)),1.);
    let broad=normalize(mix(m.normal,normal,.7));
    // The head is in the way of a lamp on its other side.
    let side=normalize(u.model[0].xyz)*sign(s.uv1.x-.5);
    var shine=vec3(0.);
    for(var i=0u;i<light_count();i++) {
        if vesper_key(i) {
            let l=(u.view*vec4(u.light_position[i].xyz,0.)).xyz;
            let sum=l+view;
            let h=sum*inverseSqrt(max(dot(sum,sum),1.e-12));
            let fresnel=.04+.96*pow(1.-clamp(dot(view,h),0.,1.),5.);
            let oil=.5*fresnel*(vesper_mirror(broad,l,view,h,min(sharp+.2,1.))-vesper_mirror(m.normal,l,view,h,sharp));
            let behind=.31831*max(-dot(normal,l),0.)*smoothstep(-.1,.3,dot(side,u.light_position[i].xyz));
            shine+=transform_light_color(s,i,u.light_color[i].rgb)*(oil+behind*through);
        }
    }
    return shine;
}

fn transform_surface(s:VertexOut,base:LitSurface)->LitSurface {
    var m=base;
    m.shadow_position=vec3(1.e6);
    let kind=u.custom[7].x;
    let near=u.custom[7].y;
    let normal=normalize(s.normal);
    let view=normalize(-s.view_position);
    let photo=EMISSIVE_MAP && (kind==1. || kind==3.);
    // The material sampled a tile of pores. Up close the skin has its own below.
    if kind==1. || kind==3. {m.normal=normalize(mix(m.normal,normal,near));}
    if photo {
        // The bitangent runs along +v.
        let skin=vesper_skin(s.uv);
        m.normal=normalize(m.normal-normalize(s.tangent.xyz)*skin.x-normalize(s.bitangent)*skin.y);
        m.roughness=mix(skin.z,.62,vesper_growth);
    }
    let fres=1.-clamp(dot(m.normal,view),0.,1.);
    let color=vesper_film.color;
    var through=vec3(0.);
    if kind==1. || kind==3. {
        let scattered=vesper_own.r<1.;
        flesh=!scattered;
        var thin=.115;
        var lips=0.;
        var place=vec3(s.uv1,s.uv2.x)*1000.;
        var pores=.6;
        if kind==1. {
            // The chart travels with the facial expressions. Red contains
            // a thickness mask, blue the signed detail of folds and lips.
            let dermis=textureSample(mr_map,mr_sampler,s.uv1).rgb;
            let xy=vec2(abs(s.uv1.x-.5)*180.,s.uv1.y*240.+1470.);
            lips=vesper_gauss(xy,vec2(0.,1533.),vec2(20.,6.5));
            let tear=vesper_gauss(xy,vec2(31.,1597.55+4.9*vesper_sq((xy.x-31.)/16.)),vec2(14.,.76));
            thin=.095+dermis.r*.71;
            let grain=vesper_noise(s.uv1*vec2(179.,245.))-.5;
            m.normal=vesper_relief(s,m.normal,(dermis.b-.5)*.0011*near);
            place=vec3((s.uv1.x-.5)*180.,xy.y,s.color.a*1000.);
            // Above 2, alpha is not the depth but how thin an ear is (template.rs), and too
            // steep for pores. Red goes three times as far through one as green and blue:
            // the fit is from "nobody" too.
            let mm=7.*(3.-s.color.a);
            through=vec3(.22,.085,.06)*exp(-vec3(.32,.95,1.05)*max(mm,1.5))*(1.-smoothstep(5.,7.,mm));
            translucent=through.r>0.;
            let large=.4*vesper_gauss(xy,vec2(40.,1577.),vec2(30.,24.))
                     +.6*vesper_gauss(xy,vec2(0.,1568.),vec2(19.,16.));
            pores=(1.-lips)*smoothstep(13.,24.,distance(xy,vec2(31.,1600.)))*(.75+large);
            m.roughness=mix(m.roughness,.20,tear*.88);
            if !photo {m.roughness=clamp(m.roughness+.073*grain*near,.235,.72);}
            // Hair stands on the skin, and there are no pores in it.
            if photo && near>0. {m.normal=vesper_relief(s,m.normal,.0005*vesper_growth*near);}
            pores*=1.-vesper_growth;
        } else if !photo {
            m.roughness=.55;
        }
        if near>0. {m.normal=vesper_pores(s,m.normal,place,pores*near);}
        // Thin tissue transmits warmer wavelengths. Use the light loop's
        // depth-tested backlighting for this single-scattering approximation.
        m.thickness_color=vec3(.23,.048,.023)*sqrt(color)*thin;
        m.thickness=vec4(.36,.015,.75,3.2);
        m.thickness_scale=1.35;
        let fuzz=fres*fres*fres*(1.-lips);
        let down=vec3(.29,.215,.175)*fuzz;
        m.light_map=down;
        if scattered {m.emissive+=color*vesper_glow;}
        else {m.light_map+=vec3(.114,.046,.029);}
    } else if kind==2. {
        // Convex wet cornea with a broad environment reflection and a
        // smaller live key reflection. Preserve lid occlusion at the rim.
        let radial=(s.uv-vec2(.5))/.203;
        let r=length(radial);
        let iris=1.-smoothstep(.7,1.18,r);
        let n=normalize(mix(normal,m.normal,.35));
        let lid=1.-.74*smoothstep(.54,1.,radial.y+.16*radial.x*radial.x);
        m.roughness=mix(.24,.155,iris);
        m.light_map=vec3(.04,.045,.06)*iris;
        let ray=reflect(-view,n);
        let world=(transpose(u.view)*vec4(ray,0.)).xyz;
        let sky=smoothstep(.14,.38,world.y)*(.033+.22*fres*fres);
        var shine=vec3(0.);
        for(var i=0u;i<light_count();i++) {
            if vesper_key(i) {
                let dir=u.light_position[i].xyz;
                let d=max(dot(dir,world),0.);
                shine+=u.light_color[i].xyz*(.61*pow(d,86.)+.025*pow(d,9.));
                // A small softbox reflected in the additional convexity
                // over the iris. Its location follows the key in view space.
                let axis=(u.view*vec4(dir,0.)).xyz;
                let glint=vesper_gauss(radial,axis.xy*.61,vec2(.132,.105));
                shine+=u.light_color[i].rgb*glint*smoothstep(.05,.78,axis.z);
            }
        }
        let energy=clamp(length(u.ambient.rgb)+length(u.light_color[0].rgb)*.38,.05,1.);
        m.emissive+=lid*(vec3(.83,.91,1.)*energy*sky+shine);
    } else if kind>=4. && kind<=7. {
        // Suppress white glints at the hairline. The satin lobe belongs
        // to the fibers exposed to light, not the shadowed roots.
        m.roughness=max(m.roughness,select(.59,.79,kind==7.));
        if kind<=5. {
            let dx=dpdx(s.view_position);
            let dy=dpdy(s.view_position);
            let fibre=dy*dpdx(s.uv.x)-dx*dpdy(s.uv.x);
            let along=select(fibre,s.bitangent,abs(s.tangent.w)>.5 && u.custom[8].w!=4.);
            let strand=along*inverseSqrt(max(dot(along,along),1.e-20));
            let streak=vesper_strands;
            m.roughness=clamp(m.roughness-.093*streak,.51,.83);
            var sheen=vec3(0.);
            for(var i=0u;i<light_count();i++) {
                if vesper_key(i) {
                    let l=(u.view*vec4(u.light_position[i].xyz,0.)).xyz;
                    let half_vector=l+view;
                    let h=half_vector*inverseSqrt(max(dot(half_vector,half_vector),1.e-12));
                    let a=dot(strand,h)+.092*streak;
                    let visibility=smoothstep(-.19,.8,dot(m.normal,l));
                    let primary=exp(-55.*a*a);
                    let secondary=.36*exp(-27.*vesper_sq(a+.28));
                    let lobe=(primary+secondary)*(.1+.90*visibility)*exp(.87*streak);
                    sheen+=u.light_color[i].rgb*lobe;
                }
            }
            let cut=u.custom[8].w;
            let matte=select(1.,.39,cut==7. || cut==9. || cut==12.);
            let damp=matte+1.34*vesper_film.moisture;
            m.emissive+=sheen*(.005+.042*sqrt(color))*(.42+.58*smoothstep(0.,.24,s.uv.y))*damp;
        }
        m.thickness_color=vec3(.047,.032,.015)*sqrt(color);
        m.thickness=vec4(.2,.01,.7,3.);
        m.thickness_scale=1.;
    } else if kind>=8. && kind<=14. {
        if kind==14. {
            let plane=normalize(cross(dpdy(s.view_position),dpdx(s.view_position)));
            m.normal=normalize(mix(m.normal,plane,.64));
        }
        m.normal=vesper_relief(s,m.normal,vesper_weave.height*near);
        if EMISSIVE_MAP && near>0. {
            let right=dpdx(vesper_chart);
            let down=dpdy(vesper_chart);
            // The chart jumps where it opens.
            let whole=f32(max(length(right),length(down))<.1);
            m.normal=vesper_tilt(s,m.normal,near*whole*vec2(dot(vesper_folds,right),dot(vesper_folds,down)));
        }
        m.roughness=clamp(m.roughness+vesper_weave.rough,.185,.94);
        if kind<=11. || kind==14. {
            let nap=fres*fres*(.26+.14*near);
            m.light_map+=vec3(.89,.925,1.)*nap;
            m.thickness_color=.18*color;
            m.thickness=vec4(.27,.018,.78,2.7);
            m.thickness_scale=.77;
        }
    }
    if kind==1. || kind==3. || (kind>=8. && kind<=14.) {
        m.normal=vesper_relief(s,m.normal,vesper_film.height*near);
    }
    if kind==1. || kind==3. {
        // Relief that a pixel does not resolve is rough. In the pit `without_sky` sees to it.
        let right=dpdx(m.normal);
        let down=dpdy(m.normal);
        let ways=min(.12*(dot(right,right)+dot(down,down)),.115);
        if vesper_own.r<1. {m.roughness=pow(pow(m.roughness,4.)+ways,.25);}
    }
    if kind>=1. && kind<=14. {
        m.roughness=clamp(m.roughness+vesper_film.rough,.136,.98);
        m.metalness*=1.-vesper_film.occlusion;
        let coat=vesper_film.moisture;
        if kind==13. && u.custom[8].w==30. {
            m.emissive+=color*.86;
        }
        if kind==13. && u.custom[8].w==31. {
            m.roughness=.17;
        }
        if kind==12. || kind==13. || coat>0. {
            let incident=vesper_horizon(reflect(-view,m.normal),m.roughness);
            let edge=pow(fres,4.);
            let leather=select(0.,.59,kind==12.);
            let f0=mix(vec3(.023*coat+.04*leather),color*.66,m.metalness);
            let reflectance=mix(f0,vec3(.44),edge);
            m.emissive+=incident*reflectance*(1.-.71*m.roughness)*max(leather,max(coat,m.metalness));
        }
    }
    m=without_sky(s,m,.48);
    // Gone before `near` switches off, 8 m away.
    let close=near*smoothstep(-8.,-5.,s.view_position.z);
    if (kind==1. || kind==3.) && near>0. {m.emissive+=close*vesper_lamps(s,m,normal,view,through);}
    return m;
}
