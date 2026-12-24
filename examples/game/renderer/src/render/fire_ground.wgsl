// A cell can be part river, part hillside. Centre each irregular patch
// on the dry fuel point, then join the ash across adjacent cells. Fetch
// the wrapped address but measure distance in unwrapped metres so even
// the -1/0 room transition samples the other side of the fire.
fn fire_ground(p:vec2<f32>,grain:f32,drift:f32)->vec2<f32>{
    let seed=floor(p*.25);
    var cover=vec2(0.);
    for(var dy=-1;dy<=1;dy++){
        for(var dx=-1;dx<=1;dx++){
            let index=vec2<i32>(seed)+vec2(dx,dy);
            let wrapped=((index%320)+320)%320;
            let room=wrapped/10;
            let tile=burn_data[1u+u32(room.y*32+room.x)];
            if tile==0u {continue;}
            let local=wrapped%10;
            let word=burn_data[tile+u32(local.y*10+local.x)];
            if word==0u {continue;}
            let item=unpack4x8unorm(word);
            let delta=p-(vec2<f32>(index)+item.xy)*4.;
            let distance=length(delta);
            // The radii remain below the four-metre lookup reach, even
            // at the roughest edge or when a tree sits astride a boundary.
            let radius=clamp(2.29+.74*drift+grain*.83,.93,3.08);
            let scar=max(item.z,item.w*.72);
            let amount=scar*(1.-smoothstep(.33*radius,radius+.67,distance));
            let coal=item.w*(1.-smoothstep(.26,radius*.83,distance));
            cover=max(cover,vec2(amount,coal));
        }
    }
    return cover;
}
