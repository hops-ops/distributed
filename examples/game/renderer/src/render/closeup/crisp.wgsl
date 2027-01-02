// A figure close to the eye, as sharp as one frame of the creator draws it. The frames that the
// temporal pass adds up lie between the pixels, and blur a face by three quarters of one: by
// all of one while it walks.
struct Figure {
    // Its place on the screen, from the top left.
    corners:vec4<f32>,
    // The depths it is between, how much sharper it gets, and how close it is.
    about:vec4<f32>,
}
struct Frame {
    // From the picture to the depth, which was drawn beside the middle of each pixel. Then
    // whether there is a picture from before.
    offset:vec4<f32>,
    figures:array<Figure,MOST>,
}
@group(0) @binding(0) var<uniform> frame:Frame;
@group(0) @binding(1) var picture:texture_2d<f32>;
@group(0) @binding(2) var depth:texture_depth_2d;
// What came out of here for the last frame.
@group(0) @binding(3) var before:texture_2d<f32>;

// So much of it stays where nothing moves.
const STEADY:f32=.75;

struct Corner {
    @builtin(position) at:vec4<f32>,
    @location(0) @interpolate(flat) about:vec4<f32>,
}
@vertex fn around(@builtin(vertex_index) i:u32,@builtin(instance_index) which:u32)->Corner {
    let figure=frame.figures[which];
    let uv=mix(figure.corners.xy,figure.corners.zw,vec2(f32(i&1u),f32(i>>1u)));
    return Corner(vec4(uv*vec2(2.,-2.)+vec2(-1.,1.),0.,1.),figure.about);
}

const LIGHT:vec3<f32>=vec3(.2126,.7152,.0722);

@fragment fn sharpen(corner:Corner)->@location(0) vec4<f32> {
    let size=vec2<i32>(textureDimensions(picture));
    let pixel=vec2<i32>(corner.at.xy);
    let grid=vec2<f32>(textureDimensions(depth));
    // How much of what is around this pixel belongs to the figure. The depth shifts by a part of a
    // pixel in each frame, and with the nearest one alone the outline would flicker.
    var cover=0.;
    for(var i=0;i<25;i++) {
        let step=vec2(i%5,i/5)-2;
        let place=(vec2<f32>(pixel+step)+.5)/vec2<f32>(size)+frame.offset.xy;
        let z=textureLoad(depth,clamp(vec2<i32>(place*grid),vec2(0),vec2<i32>(grid)-1),0);
        let share=f32((3-abs(step.x))*(3-abs(step.y)))/81.;
        cover+=select(0.,share,z>corner.about.x && z<corner.about.y);
    }
    if cover==0. {discard;}

    var near:array<vec3<f32>,9>;
    var mean=vec3(0.);
    var was=vec3(0.);
    var low=vec3(9.);
    var high=vec3(0.);
    var across=vec2(0.);
    for(var i=0;i<9;i++) {
        let step=vec2(i%3,i/3)-1;
        let at=clamp(pixel+step,vec2(0),size-1);
        near[i]=textureLoad(picture,at,0).rgb;
        let share=f32((2-abs(step.x))*(2-abs(step.y)))/16.;
        mean+=share*near[i];
        was+=share*textureLoad(before,at,0).rgb;
        low=min(low,near[i]);
        high=max(high,near[i]);
        across+=vec2<f32>(step*(2-abs(step.yx)))*dot(near[i],LIGHT);
    }
    let middle=dot(near[4],LIGHT);
    let least=dot(low,LIGHT);
    let most=dot(high,LIGHT);
    let room=.15*(high-low);

    // Less of it where hair ends in front of skin, or a dark line goes round the head. No pixel
    // gets much lighter or darker than those beside it, so nothing starts to sparkle.
    let inside=smoothstep(.7,1.,cover);
    let steep=(most-least)/(most+least+.02);
    let gain=corner.about.z*inside*(1.-.8*smoothstep(.25,.85,steep));
    let light=clamp(middle+gain*(middle-dot(mean,LIGHT)),least-dot(room,LIGHT),most+dot(room,LIGHT));
    let sharp=near[4]*max(light,0.)/max(middle,.004);

    // At the outline it does the opposite: it evens out the steps, along the edge and not across.
    let edge=vec2(-across.y,across.x)/max(length(across),.0001);
    var even=vec3(0.);
    var all=0.;
    for(var i=0;i<9;i++) {
        let step=vec2<f32>(vec2(i%3,i/3)-1);
        let off=vec2(dot(step,edge),dot(step,vec2(edge.y,-edge.x)));
        let share=exp(-.4*off.x*off.x-2.5*off.y*off.y);
        even+=share*near[i];
        all+=share;
    }
    let outline=corner.about.w*(1.-inside)*smoothstep(0.,.15,cover);
    let now=mix(sharp,even/all,outline);

    // What stands still keeps most of the last frame, for a sharper picture flickers more. What
    // moves by more than half a pixel keeps nothing, or it would be blurred again.
    let change=abs(dot(was-mean,LIGHT))/(most-least+.01);
    let still=frame.offset.z*corner.about.w*smoothstep(0.,.15,cover)*(1.-smoothstep(.1,.35,change));
    let last=clamp(textureLoad(before,pixel,0).rgb,low-room,high+room);
    return vec4(mix(now,last,STEADY*still),1.);
}
