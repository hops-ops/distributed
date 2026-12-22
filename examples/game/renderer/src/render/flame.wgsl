fn deform(p:vec3<f32>, n:vec3<f32>, uv:vec2<f32>)->vec3<f32>{
    let right=vec3(u.view[0].x,u.view[1].x,-u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,-u.view[2].y);
    return p+right*uv.x*1.05+mix(up,vec3(0.,1.,0.),.65)*(uv.y*3.1-.32);
}
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let t=climate.field.x+8.*s.color.x;
    let h=s.uv.y*3.1-.32;
    let x=s.uv.x-climate.field.y*.22*max(h,0.);
    let power=dot(climate.heat.yzw,vec3(.17,.18,.30))+dot(climate.edge.xy,vec2(.18,.17));
    let swirl=x+.083*sin(8.*h-6.*t)+.06*sin(16.*h-9.*t+x*4.);
    let plume=exp(-4.8*swirl*swirl)*smoothstep(.48,1.6,h)*(1.-smoothstep(1.6,2.75,h));
    let glow=max(0.,1.-length(vec2(x,h-.37)))*power;
    var rgb=mix(vec3(.20,.17,.17),vec3(1.,.36,.045),glow);
    var opacity=.19*plume+.66*glow*glow;
    for(var i=0;i<5;i++){
        let f=f32(i)-2.;
        let hot=select(climate.heat[min(i+1,3)],climate.edge[max(i-3,0)],i>2);
        let scale=max(.08,.32+.43*hot+.25*cos(f*1.23)+.16*sin(9.*t+f*3.));
        let y=h/scale;
        let d=abs(x-f*.115+(.045+.092*y)*sin(6.*y-9.*t+f*2.5));
        let shape=(1.-smoothstep(.025,.17,d+.12*y))*(1.-smoothstep(.55,1.1,y))*smoothstep(-.07,.09,h);
        let tint=mix(vec3(1.,.12,.008),vec3(1.,.93,.32),smoothstep(.05,.85,shape));
        rgb=mix(rgb,tint,smoothstep(.0,.38,shape));
        opacity=max(opacity,smoothstep(.0,.23,shape));
        let age=fract(t*.65+f*.382);
        let spark=vec2(x-.16*sin(f*18.+t*5.)-.13*f,h-.46-1.88*age);
        let ember=(1.-smoothstep(.008,.029,length(spark*vec2(1.,.55))))*(1.-age);
        rgb=mix(rgb,vec3(1.,.62,.09),ember);
        opacity=max(opacity,ember);
    }
    let v=s.view_position;
    let mask=(1.-smoothstep(.55,1.3,length(v.xy)))*smoothstep(.6,1.6,climate.edge.z+v.z);
    return vec4(rgb,opacity*(1.-mask));
}
