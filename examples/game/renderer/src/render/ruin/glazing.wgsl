// Window glass, laid over what is behind it: the sky that it mirrors, the more
// the flatter one looks at it, its dirt, and green where one looks into its
// edges. It has a pass of its own, after the water and before the rain.
// Of the city's lamps there are cards that show how they light the air. All of a
// card is in its lamp (Works::flame) until it turns to the eye here, a little in
// front of the wall. The room that holds them is mirrored in Z.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    if uv.x<500. {return p;}
    let at=uv-1000.;
    let right=vec3(u.view[0].x,u.view[1].x,-u.view[2].x);
    let up=vec3(u.view[0].y,u.view[1].y,-u.view[2].y);
    let back=normalize(u.camera.xyz-(u.model*vec4(p,1.)).xyz)*vec3(1.,1.,-1.);
    return p+right*at.x+up*at.y+.35*back;
}
// What a ray meets that leaves a pane outside: clouds, hills, or the trees and
// the grass around the house.
fn mirrored(ray:vec3<f32>,day:f32)->vec3<f32>{
    let around=ray.xz/max(length(ray.xz),1.e-4);
    let crowns=grains(vec3(around*3.,1.),.22).x*.6+grains(vec3(around*3.,2.),.055).x*.4;
    let slope=ray.y/max(length(ray.xz),1.e-4);
    let leaf=grains(vec3(around*3.,slope*2.),.030).x;
    let wood=vec3(.060,.085,.036)*(.45+.9*leaf);
    let grass=vec3(.150,.180,.080);
    let light=.10+.75*day*(.45+.55*climate.solar.w);
    let ground=mix(wood,grass,smoothstep(-.02,-.10,slope))*light+climate.haze.rgb*.10;
    let over=smoothstep(-.012,.012,slope-.03-.24*crowns);
    if over<=0. {return ground;}
    let sky=sea_sky(ray,climate.sun.xyz,climate.moon.xyz,climate.sun.w,climate.moon.w);
    return mix(ground,min(sky,vec3(1.6)),over);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let side=i32(round(s.uv1.y))/8192-1;
    let q=vec3(s.uv,s.uv1.x);
    let tone=s.color.r;
    let own=q+vec3(tone*17.3,fract(tone*7.3)*13.,fract(tone*3.7)*11.);
    let on=select(select(q.xy,q.xz,side==1),q.yz,side==0);
    let up=uphill(on,s.position.y);
    let gap=s.uv2-abs(on);
    let pixel=max(length(fwidth(s.view_position))*.7,1.e-5);
    let clear=1.-max(opened(s),sight_fog(s.view_position));
    if clear<=0. {discard;}
    let ware=(i32(round(s.uv1.y))%8192)/32;
    if ware==7 {
        // Drops and mist throw a part of the light back.
        let r=length(s.uv-1000.)/s.uv2.x;
        let rim=max(1.-r*r,0.);
        let much=.022/(r*r+.020)+.10*exp(-7.*r*r);
        return vec4(vec3(1.,.60,.28)*evening()*much*rim*rim*(.40+.8*climate.field.z+min(murk(),1.))*clear,0.);
    }

    let eye=normalize((vec4(s.view_position,0.)*u.view).xyz);
    let flat_=normalize((vec4(s.normal,0.)*u.view).xyz);
    let a=normalize(cross(flat_,vec3(.13,.31,.94))); let b=cross(flat_,a);
    // Old panes were blown and rolled out, so they wave, and no two sit alike in
    // their putty.
    let wave=grains(own*vec3(1.,.45,1.),.085)-.5;
    var lean=.020*wave.xy+.030*(roll(vec3(tone*991.,5.,1.)).xy-.5);
    let torn=grains(own,.0032);
    if side==3 {lean=1.4*(torn.xy-.5);}
    let town=ware==5;
    // Those in a street are plate glass, which hardly waves.
    if town && side==2 {lean*=.25;}
    let n=normalize(flat_+a*lean.x+b*lean.y);
    let facing=clamp(-dot(eye,n),.02,1.);
    let here=indoors(s.position-eye*.20);
    let much=min(sheen(facing,select(1.35,4.2-3.4*here,town)),select(1.35,.70,town));
    let ray=reflect(eye,n);

    let day=climate.sun.w;
    let there=indoors(s.position+eye*.20);
    let beam=sunbeam(s.position)*(1.-underground(s.position));
    let sun=climate.solar.rgb*climate.solar.w*beam;
    let sky=mix(vec3(.030,.038,.056),vec3(.52,.56,.62),day)*(1.-.45*here);
    var mirror=vec3(0.);
    if town {mirror=across(ray,0.);} else if here<1. {mirror=mirrored(ray,day);}
    if here>0. {mirror=mix(mirror,hall(s.position,ray,vec3(.24,.22,.19)*day,0.),here);}
    var color=mirror*much;
    // The eye is used to the light outside, so a room looks darker from there.
    var cover=much*.5+.03+.30*there*(1.-here)*day;

    // Dust sticks to the putty, and most where rain dries last.
    let film=grains(own,.040);
    let low=dot(on,up)+dot(s.uv2,abs(up));
    let corner=exp(-(max(gap.x,0.)+max(gap.y,0.))/.022);
    let dirt=clamp(.050*film.x*film.y+.30*corner*(.4+film.x)+.20*exp(-min(gap.x,gap.y)/.0040)+.10*exp(-low/.030)*film.z,0.,.6)*step(1.5,f32(side))*step(f32(side),2.5);
    let lit=sky+.55*sun*abs(dot(flat_,climate.sun.xyz));
    color=mix(color,vec3(.40,.365,.300)*lit,dirt);
    cover=max(cover,dirt);

    // Into an edge one looks far through the glass, and that is green.
    let rim=smoothstep(.12,.40,s.color.a);
    let glow=lit*1.5+.4*sun;
    if side<2 || side==3 {
        let deep=mix(vec3(.070,.260,.190),vec3(.55,.74,.68),select(.12,.65*torn.z,side==3));
        color=mix(deep*glow,mirror,.35*much);
        cover=.78;
    } else {
        color=mix(color,vec3(.42,.60,.54)*glow,.55*rim);
        cover=max(cover,.55*rim);
    }
    // A jar is clear, a bottle of wine green and one of oil golden. One looks
    // through the more glass the nearer to its outline.
    if ware>1 && ware<5 {
        let tinted=select(select(vec3(.300,.270,.050),vec3(.022,.050,.018),ware==3),vec3(.62,.68,.64),ware==2);
        let along=pow(1.-facing,2.5);
        color=mix(tinted*lit*(.45+.9*along),mirror,clamp(much,0.,1.));
        cover=mix(select(.80,.07,ware==2),.90,max(along,much));
        let up=q.x/max(s.uv2.x,.001);
        if ware==3 && side<3 && up>-.62 && up<-.02 {
            let word=step(.35,grains(vec3(q.x*1.,own.yz*.6),.007).x)*step(abs(up+.22),.09);
            color=mix(vec3(.62,.57,.45),vec3(.16,.04,.03),.8*word)*lit*(.35+.65*facing);
            cover=1.;
        }
    }
    // Only the closest house has light of its own in its rooms. In the others one
    // sees no more than that somebody is home.
    let home=abs(s.position.xz-.5*(climate.house[0].xy+climate.house[0].zw))-.5*abs(climate.house[0].zw-climate.house[0].xy);
    let away_=evening()*smoothstep(.3,.6,max(home.x,home.y))*step(1.5,f32(side))*step(f32(side),2.5);
    if away_>0. && ware==0 {
        let lamp=grains(s.position,2.6).x;
        let things=grains(s.position*vec3(1.,.7,1.),.34).x;
        let warm=LAMP*.36*(.50+.75*smoothstep(.25,.75,lamp))*(1.-.45*smoothstep(.48,.62,things));
        color=mix(color,warm+.5*color,away_*(1.-dirt));
        cover=mix(cover,.82,away_);
    }
    // Drops, each a small lens that shows the world upside down. Large ones run
    // down and leave a trail of small ones.
    let rain=climate.field.z*(1.-here);
    if rain>.03 && side==2 && pixel<.0030 {
        for(var k=0;k<2;k++) {
            let wide=select(.0075,.019,k==1);
            let cell=on/wide+roll(vec3(tone*31.,f32(k),2.)).xy;
            let r=roll(vec3(floor(cell),tone*97.+f32(k)));
            let to=(fract(cell)-.22-.56*r.xy)*wide;
            let size=wide*(.05+.15*r.x*r.y);
            let drop=step(fract(r.z*7.3),.45*min(rain*1.6,1.))*(1.-smoothstep(size-.5*pixel,size+.5*pixel,length(to)))*(1.-smoothstep(.0015,.0030,pixel));
            let bright=smoothstep(-.7,.7,-dot(to,up)/size);
            color=mix(color,mix(vec3(.05,.06,.04),climate.haze.rgb,bright),.50*drop);
            cover=mix(cover,.55,drop);
        }
    }
    // The sun itself.
    let toward=max(dot(ray,climate.sun.xyz),0.);
    color+=sun*(9.*pow(toward,1400.)+.8*pow(toward,120.))*(much+.04);
    // The eye is used to the room, so what is outside dazzles it a little.
    color+=.18*here*(1.-there)*day*vec3(.95,1.,1.05)*(1.-.5*dirt);
    let settled=deposition(s.position);
    let snow=.94*settled.x*smoothstep(.35,.80,s.local_normal.y);
    color=mix(color,SNOW*lit*1.3,snow);
    cover=max(cover,snow);
    // A lamp's glass is dusty, and full of light once there is a flame behind it.
    if ware==1 {
        let to=(on-vec2(-.06*s.uv2.x,0.))/s.uv2;
        let flame=.75+4.5*exp(-5.*dot(to,to));
        color=mix(mix(color,vec3(.42,.40,.35)*lit,.30+.25*film.y),vec3(1.10,.70,.34)*flame*(.86+.28*film.x),evening());
        cover=mix(max(cover,.45),1.,evening());
    }
    // Paper on hoops: the flame shows through its middle, and less at the rim.
    if ware==6 {
        let hoop=abs(fract(s.uv.x/.030)-.5);
        let ribs=1.-.42*(1.-smoothstep(.03,.12+pixel/.030,hoop))*(1.-smoothstep(.3,1.,pixel/.030));
        let dye=mix(vec3(.80,.30,.10),vec3(.84,.62,.36),step(.5,fract(tone*7.7)));
        let through=dye*vec3(1.35,.95,.62)*(.35+2.1*facing*facing*exp(-22.*(s.uv.x-.15)*(s.uv.x-.15)));
        color=mix(dye*(.62*lit+.10),through,evening())*ribs*(.86+.28*film.y);
        cover=1.;
    }
    return vec4(color,clamp(cover,0.,1.))*clear;
}
