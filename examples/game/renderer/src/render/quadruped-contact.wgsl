// Estimate how much of the sky a ball blocks from a patch of fur.
// Soften the cosine at the tangent plane over the ball's angular radius.
fn shelter(to:vec3<f32>,r:f32,n:vec3<f32>)->f32 {
    let len2=max(.0001,dot(to,to));
    let face=dot(n,to)*inverseSqrt(len2);
    let cover=min(1.,r*r/len2);
    let hemi=.5*(face+sqrt(face*face+.49*cover));
    return clamp(hemi*cover,0.,1.);
}

// The regular shadow map catches direct light. Short-range ambient
// occlusion keeps the jaw, collar and tag in contact with the coat.
fn coat_occlusion(s:VertexOut,part:f32)->f32 {
    let species=i32(u.custom[0].x)-3;
    let cat=species==1;
    let goat=species==2;
    let p=s.local_position;
    let n=s.local_normal*inverseSqrt(max(1.e-8,dot(s.local_normal,s.local_normal)));
    let pivots=head_bind[species];
    let skull=pivots.zw;
    let neck=pivots.xy;
    let radius=select(select(.148,.158,cat),.129,goat);
    let face=select(select(vec2(.177,-.041),vec2(.131,-.051),cat),vec2(.163,-.088),goat);
    let nod=u.custom[2];
    let twist=neck_twist(nod.z);
    let rise=neck_rise(neck);
    let chest=vec3(neck,0.)+rise;
    let pivot=on_neck(vec3(skull,0.),neck,twist,1.)+rise;
    let jaw=turn_head(vec3(skull+face,0.),skull,twist);
    let nose=on_neck(jaw,neck,twist,1.)+rise;
    let crown=mix(pivot,nose,.18)+vec3(0.,.016,0.);
    let throat=mix(chest,pivot,.43);
    let shade=shelter(crown-p,radius,n);
    let snout=shelter(nose-p,.09,n);
    let bib=shelter(chest-p,select(.182,.151,cat),n);
    let ruff=shelter(throat-p,select(.16,.14,cat),n);
    let overhead=shelter(crown-p,radius,vec3(0.,1.,0.));
    let head=max(shade,snout)+.39*overhead;
    let body=max(bib,ruff);
    var occlusion=1.-(1.-.83*head)*(1.-.68*body);
    // Fade the collar's oblique band out before it crosses the shoulder.
    if part==0. {
        let hinge=tag_hinge[species].xy;
        let badge=vec3(hinge+vec2(.007,select(select(-.056,-.048,cat),-.069,goat)),0.);
        let pendant=pendant_pose(badge,neck,skull,twist)+rise;
        let charm=shelter(pendant-p,select(.044,.033,cat),n);
        let band=abs(dot(p-throat,vec3(animal_turn(vec2(.167,.986),nod.x*.65),0.)));
        let edge=1.-smoothstep(.016,.079,band);
        let back=1.-smoothstep(.17,.238,length(p-throat));
        occlusion=1.-(1.-occlusion)*(1.-.60*charm)*(1.-.46*edge*back);
    }
    return min(.75,occlusion);
}
