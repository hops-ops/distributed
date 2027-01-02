// A figure close to the eye, as sharp as one frame of the creator draws it. The frames that the
// temporal pass adds up lie between the pixels, and blur a face by three quarters of one: by
// all of one while it walks.
struct Figure {
    // Its place on the screen, from the top left.
    corners:vec4<f32>,
    // The depths it is between, and how much sharper it gets.
    about:vec4<f32>,
}
struct Frame {
    // From the picture to the depth, which was drawn beside the middle of each pixel.
    offset:vec4<f32>,
    figures:array<Figure,MOST>,
}
@group(0) @binding(0) var<uniform> frame:Frame;
@group(0) @binding(1) var picture:texture_2d<f32>;
@group(0) @binding(2) var depth:texture_depth_2d;

struct Corner {
    @builtin(position) at:vec4<f32>,
    @location(0) @interpolate(flat) about:vec4<f32>,
}
@vertex fn around(@builtin(vertex_index) i:u32,@builtin(instance_index) which:u32)->Corner {
    let figure=frame.figures[which];
    let uv=mix(figure.corners.xy,figure.corners.zw,vec2(f32(i&1u),f32(i>>1u)));
    return Corner(vec4(uv*vec2(2.,-2.)+vec2(-1.,1.),0.,1.),figure.about);
}

@fragment fn sharpen(corner:Corner)->@location(0) vec4<f32> {
    let size=vec2<i32>(textureDimensions(picture));
    let pixel=vec2<i32>(corner.at.xy);
    let color=textureLoad(picture,pixel,0);
    let grid=vec2<f32>(textureDimensions(depth));
    var mean=0.;
    var all=0.;
    var low=9.;
    var high=0.;
    var middle=0.;
    for(var i=0;i<9;i++) {
        let step=vec2(i%3,i/3)-1;
        let at=clamp(pixel+step,vec2(0),size-1);
        let place=(vec2<f32>(at)+.5)/vec2<f32>(size)+frame.offset.xy;
        let z=textureLoad(depth,clamp(vec2<i32>(place*grid),vec2(0),vec2<i32>(grid)-1),0);
        // What lies behind the figure has no part in this, or the edge of it would gleam.
        if z<corner.about.x || z>corner.about.y {
            if i==4 {discard;}
            continue;
        }
        let light=dot(textureLoad(picture,at,0).rgb,vec3(.2126,.7152,.0722));
        let share=f32(2-abs(step.x))*f32(2-abs(step.y));
        mean+=share*light;
        all+=share;
        low=min(low,light);
        high=max(high,light);
        if i==4 {middle=light;}
    }
    // Less of it at the outline and where hair ends in front of the sky, or a dark line goes round
    // the head.
    let steep=(high-low)/(high+low+.02);
    let gain=corner.about.z*all*all/256.*(1.-.8*smoothstep(.25,.85,steep));
    // No pixel gets much lighter or darker than those beside it, so nothing starts to sparkle.
    let room=.15*(high-low);
    let light=clamp(middle+gain*(middle-mean/all),low-room,high+room);
    return vec4(color.rgb*max(light,0.)/max(middle,.004),color.a);
}
