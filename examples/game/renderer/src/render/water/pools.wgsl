// 32 by 32 phase addresses point into the resident half-metre surveys.
// Each post holds two absolute elevations, in biased millimetres.
// The same interpolation clock drives the natural and combat-grid sheets.
@group(1) @binding(5) var<storage,read> pool_data:array<u32>;

fn pool_tile(key:vec2<i32>)->u32{
    let tile=key&vec2(31);
    return pool_data[u32(tile.y*32+tile.x)];
}

// Shear the fast ripples around a slower pair of eddies. Both periods
// close on the 32-room seam. The zero path covers undisturbed water.
fn inlet(uv:vec2f,t:f32,rush:f32)->vec3f{
    if rush<=0. {return vec3f(0.);}
    let p=uv*6.2831853;
    let curl=sin(vec2f(dot(p,vec2f(31.,-11.))+1.6*t,dot(p,vec2f(8.,19.))-1.3*t));
    let wave=vec2f(dot(p,vec2f(72.,39.))-7.*t,dot(p,vec2f(-35.,94.))+4.*t);
    let ripple=sin(wave+2.36*curl+1.18*curl.yx);
    let fold=abs(ripple.x+.72*ripple.y+.42*curl.y);
    let foam=(1.-smoothstep(.04,.58,fold))*(.44+.27*curl.x+.23*ripple.y);
    return vec3f(ripple,foam)*rush;
}

fn pool_height(uv:vec2<f32>,time:f32,regional:f32)->vec2<f32>{
    let key=vec2<i32>(floor(uv));
    let cell=vec2<u32>(round(fract(uv)*80.));
    var start=pool_tile(key);
    var pos=cell;
    // At the positive edge use the owner's column, falling back to
    // the local mirror while a newly joined neighbour is streaming.
    if start==0u && cell.x==0u {
        start=pool_tile(key-vec2(1,0));
        pos.x=80u;
    }
    if start==0u && cell.y==0u {
        start=pool_tile(key-vec2(0,1));
        pos=vec2(cell.x,80u);
    }
    if start==0u && all(cell==vec2u(0u)) {
        start=pool_tile(key-vec2(1,1));
        pos=vec2u(80u);
    }
    if start==0u {return vec2(regional,0.);}
    let sample=pool_data[start+1u+pos.y*81u+pos.x];
    if (sample>>16u)==0u {return vec2(regional,0.);}
    let age=time-bitcast<f32>(pool_data[start]);
    // The animation clock wraps. A settled pond never goes back one
    // observation when it does. Send the recent change to the fragment
    // pass along with the mask, avoiding another storage lookup there.
    let elapsed=select(age,1.,age<0.);
    let old=f32(sample&65535u);
    let next=f32(sample>>16u);
    let h=mix(old,next,saturate(elapsed*10.));
    let rush=smoothstep(3.,65.,abs(next-old))*(1.-smoothstep(.1,.5,elapsed));
    return vec2((h-16384.)*.001,1.+rush);
}
