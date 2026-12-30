@group(1) @binding(2) var<storage,read> grove:array<vec4<f32>>;

// Alder stands cluster in wet lowlands. The older pines have more
// exposed trunk and flatter sprays than the deep conical firs.
fn alder(tree:vec4<f32>,seed:f32)->bool{
    let sheltered=1.-smoothstep(35.,108.,tree.y);
    return seed+.59*value2(tree.xz*.017)+.14*sheltered>1.31;
}

fn deform(p:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let tree=grove[vertex_instance_index+u32(flight.track.z)];
    let range=distance(tree.xyz,u.camera.xyz);
    if range>4590. {return tree.xyz;}
    let seed=spark(tree.xz);
    let broad=alder(tree,seed);
    let angle=seed*TAU_F;
    let spread=.736+.704*spark(tree.zx+.06);
    let offset=turn2(p.xz,angle)*select(spread,1.12+.37*spread,broad);
    var h=p.y;
    if uv.x>1.5 {
        // Fade the sloped crown into the trunk below the viewing
        // horizon. The three vertical planes suffice at grazing angles.
        let look=u.camera.xyz-tree.xyz;
        if look.y<.008*length(look.xz) {return tree.xyz;}
        h=select(p.y,.488+.49*p.y,broad);
    }
    let gust=sin(clockTime()*1.38+tree.z*.061+tree.x*.049)*.009;
    let bend=vec2((seed-.5)*.073+gust,.055*(spark(tree.xz+.82)-.46));
    let crown=offset+bend*h*h;
    let fade=1.-smoothstep(3400.,4580.,range);
    return tree.xyz+vec3(crown.x,h-.022,crown.y)*(tree.w*fade);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let tree=grove[s.instance_index+u32(flight.track.z)];
    let seed=spark(tree.xz);
    let broad=alder(tree,seed);
    let crown=s.uv.x>1.5;
    let v=s.uv1;
    let h=clamp((s.position.y-tree.y)/tree.w+.022,0.,1.);
    let w=select(abs(v.x),length(v),crown);
    let bark=!crown && w<.047*(1.-h) && h<.69;
    let side=select(-1.,1.,v.x>0.);
    let id=seed*43.1+side*.84;
    // Each bough has its own span, droop and gaps. Filter the smaller
    // needles as they approach the size of a pixel in the distance.
    let far=smoothstep(50.,340.,distance(u.camera.xyz,s.position));
    let frost=mix(spark(floor(v*vec2(101.,212.)+id)),.52,far);
    let mass=value2(v*vec2(7.4,17.)+id);
    let twigs=value2(v*vec2(28.,63.)+id+mass);
    let up=h+w*(.062+.087*seed)+.049*mass;
    let rank=up*(15.+11.*seed)+id;
    let branch=spark(vec2(floor(rank),id));
    let plume=sin(3.141592*fract(rank));
    let opening=.063+.318*pow(spark(tree.zx+.12),2.);
    let skirt=smoothstep(opening-.087,opening+.028,up);
    let tips=pow(max(0.,1.112-up),.53+.39*seed);
    var limit=skirt*tips*(.738+.37*mass)*(.487+.46*branch+.263*plume);
    var gap=twigs*.44+.20*plume+.16*mass+frost*.25;
    if broad {
        let y=(h-.657)*2.94;
        let lobe=value2(vec2(w,h)*vec2(3.8,8.1)+seed*32.);
        limit=sqrt(max(0.,1.-y*y))*(.414+.35*lobe+.417*mass);
        gap+=.18*(lobe-.45);
    }
    if crown {
        limit=select(.49,.613,broad)+.422*mass;
        gap+=.09;
    }
    let needles=(.79+twigs*.43)*limit+(.5-frost)*.135;
    let silhouette=mix(needles,limit,far);
    if !bark && (w>silhouette || gap<.342-.196*far) {discard;}
    let dir=normalize(s.position.xz-tree.xz+vec2(.0001));
    let facing=dot(dir,SUN.xz);
    let light=.267+.56*h+.292*facing+.36*twigs+.362*mass;
    let bough=(.593+.346*plume+.215*frost)*light;
    let spruce=mix(vec3(.066,.106,.044),vec3(.215,.270,.112),seed*seed);
    let spring=mix(vec3(.125,.251,.093),vec3(.326,.409,.148),spark(tree.xz+.229));
    let tint=select(spruce,spring,broad);
    let leaf=tint*bough+vec3(.084,.064,.022)*max(0.,facing+.33)*smoothstep(.15,.93,h);
    let trunk=vec3(.138,.109,.073)*(.64+.42*frost);
    let rgb=select(leaf,trunk,bark && (gap<.41 || limit<.06));
    let sky=ridgeLight(s.position);
    return vec4(veil(rgb*flight.light.yzw*(.372*sky.y+.61*sky.x*cloudShadow(tree.xyz)),s.position),1.);
}
