// Hair is authored in head space, in metres. First sample the shaped skull,
// then lay guides from a shared short undergrowth into the final silhouette.
import * as T from 'three';
import { Strips } from '/fibre.mjs';
import { random, clamp } from '/complexion.mjs';

const { sin, cos, abs, PI, sqrt, exp }=Math;
const tau=PI*2, V=(...v)=>new T.Vector3(...v);
const axis=(a, t=0)=>V(sin(a)*cos(t),sin(t),cos(a)*cos(t));
const smooth=t=>clamp(t)**2*(3-2*clamp(t));
const blend=(a,b,t)=>a+(b-a)*t;
const scale=(p,x,y,z)=>p.clone().multiply(V(x,y,z));

function base(ctx, crown) {
	const center=V(0,crown-.104,.036);
	const face = new T.Mesh(ctx.group.getObjectByName('Face').geometry,
		new T.MeshBasicMaterial({side:T.DoubleSide}));
	// Near the ears always use the cranium, not the outside of the ear.
	const rings=16, width=48, dome=[];
	for(let j=0;j<=rings;j++){
		const row=[];
		for(let i=0;i<width;i++){
			const a=tau*i/width;
			const bottom=1.49-.49*cos(a)-.09*exp(-(((cos(a)-.24)*6)**2))+.15*Math.max(0,-cos(a));
			const t=.006+(bottom-.006)*j/rings;
			const dir=scale(axis(a,PI/2-t),.079,.109,.095);
			const ray=new T.Raycaster(center.clone().addScaledVector(dir,2),dir.clone().normalize().negate());
			const hit=ray.intersectObject(face)[0];
			const fit=hit && hit.point.distanceTo(center)<dir.length()+.009? hit.point : center.clone().add(dir);
			row.push(fit);
		}
		dome.push(row);
	}
	face.material.dispose();
	const at=(a,t,h=0)=>{
		const u=((a/tau)%1+1)%1*width, v=clamp(t)*rings;
		const i=Math.floor(u)%width,j=Math.min(rings-1,Math.floor(v));
		const pt=row=>row[i].clone().lerp(row[(i+1)%width],u-Math.floor(u));
		const p=pt(dome[j]).lerp(pt(dome[j+1]),v-j);
		return p.addScaledVector(p.clone().sub(center).normalize(),h);
	};
	const roots=new Strips();
	for(let j=0;j<=rings;j++) for(let i=0;i<=width;i++){
		const u=i/width,v=j/rings;
		const a=tau*u, d=.0036+.0011*cos(a*15+v*4)-.0065*smooth((v-.79)*5);
		const p=at(a,v,d);
		const k=roots.add(p,p.clone().sub(center).normalize(),.065+.062*(1-v),u*4,.02+v*.13);
		if(i&&j)roots.join(k-1,k,width+1);
	}
	roots.emit(ctx,'Roots',ctx.group.getObjectByName('Windswept'));
	return {center,at};
}

function brush(ctx,id,center) {
	const main=new Strips(),fine=new Strips(),rand=random(8191*id);
	const noise=()=>rand()-.5;
	// Transport a perpendicular frame along each guide to keep ribbons
	// continuous at bends and let the fragment stage read strand direction.
	function lock(path,radius,opts={}){
		const {steps=8,card=false,light=.14+.13*rand(),single=false,sides=5,
			length=1,ring=t=>.055+.99*(1-t**2),normal,roll=0}=opts;
		const curve=typeof path==='function'?path:(t=>s=>t.getPoint(s))(new T.CatmullRomCurve3(path));
		let up=normal?.clone()??curve(.42).sub(center).normalize();
		const guide=t=>{
			const p=curve(t);
			const tan=curve(Math.min(1,t+.006)).sub(curve(Math.max(0,t-.006))).normalize();
			if(abs(up.dot(tan))>.985)up=abs(tan.y)>.8?V(1,0,0):V(0,1,0);
			const side=up.clone().cross(tan).normalize();
			up=tan.clone().cross(side).normalize();
			if(roll)up.applyAxisAngle(tan,roll/steps);
			return {center:p,up,side,ring:ring(t),arc:t*length};
		};
		(card?fine:main).tuft(guide,steps,card?2:sides,radius,rand(),light,single);
	}
	function cluster(path,r,opts={}) {
		const {frizz=.002, wisps=1}=opts;
		lock(path,r,opts);
		for(let i=0;i<wisps;i++){
			const single=i%2===1, phase=tau*rand();
			const offset=axis(phase,noise()*2);
			lock(t=>path(t).clone().addScaledVector(offset, r*(.6+.37*sin(3*t)) + frizz*t*sin(8*t+phase)),
				single?.00036:r*.7,{...opts,card:true,single});
		}
	}
	return { lock,cluster,rand,noise,add(strips){
		const offset=main.p.length/3;
		for(const k of ['p','normal','color','uv'])main[k].push(...strips[k]);
		main.index.push(...strips.index.map(i=>i+offset));
	},finish(){
		main.emit(ctx,'Groom_'+id,ctx.group.getObjectByName('Windswept'));
		fine.emit(ctx,'Flyaways_'+id,ctx.group.getObjectByName('Flyaways_0'));
	}};
}

// Clippers at the temples, longer brushed-back ridge at the hairline.
function crop(b,cap,id){
	const {at,center}=cap,{rand,noise,cluster}=b;
	const spikes=id===15,quiff=id===8;
	for(let i=0;i<103;i++){
		const a=i*2.399963,t=sqrt((i+.36)/103)*.86;
		const front=smooth(.14+cos(a)*t*1.36);
		const dir=at(a,t).sub(center).normalize();
		const phase=rand()*tau;
		const h=(.8+rand()*.29)*(spikes?.026+.049*(1-t*.69)+.013*front:
			quiff?.008+.037*front:.005+.014*front);
		const p=u=>{
			const flow=quiff?.48:.23;
			const t1=t-(spikes?0:flow*u*(front*.87+.25)*cos(a));
			const a1=a+(spikes?0:u*(.16+.19*sin(a)+.086*sin(phase)));
			const r=at(a1,abs(t1),-.003+h*(1-(u-1)**2));
			if(spikes){
				r.z-=u*(.014+.026*u)*(.53+front);
				r.x+=u*u*.018*sin(phase)+.009*u;
				r.y+=.017*u*u;
			}else{
				const k=sin(PI*u);
				r.z-=(quiff?.055:.032)*u*(.39+.62*front);
				r.x+=.012*sin(phase)*u+(quiff?.041:.009)*front*u;
				r.y+=front*(quiff?.027:.006)*k-h*.49*u*u;
				r.addScaledVector(dir,-h*(1-front)*u*u-.013*clamp(-cos(a)*t*2)*u);
			}
			return r;
		};
		cluster(p,(spikes?.0135:.013)+.003*noise(),{steps:7,normal:dir,length:spikes?.81:.24+.19*front,
			ring:u=>.027+(.83+.21*sin(PI*u))*(1-u**(spikes?1.36:2.9)),wisps:i%3===0?2:1});
	}
}

function curls(b,cap,afro){
	const {center,at}=cap,{cluster,rand,lock}=b;
	const o=center.clone().add(V(0,afro?.045:.069,afro?-.006:.011));
	const size=afro?V(.12,.117,.135):V(.091,.075,.107);
	const direction=(a,v)=>{
		const front=Math.max(0,cos(a));
		const angle=v*((afro?1.794:2.12)+.25*Math.max(0,-cos(a))-.48*front);
		return axis(a,PI/2-angle);
	};
	const puff=(a,v)=>{
		const d=direction(a,v);
		const rough=1+.031*sin(28*a+v*9)*sin(v*41)+.018*cos(19*a-v*59);
		const p=d.clone().multiply(size).multiplyScalar(rough).add(o);
		return p.lerp(at(a,.85),smooth((v-.86)*6.85));
	};
	const volume=new Strips();
	for(let j=0;j<=15;j++)for(let k=0;k<=44;k++){
		const a=tau*k/44,v=(j+.035)/15.05;
		const i=volume.add(puff(a,v),direction(a,v),.094+rand()*.026,k/8,.12+v*.39);
		if(j&&k)volume.join(i-1,i,45);
	}
	b.add(volume);
	const count=afro?155:98;
	for(let i=0;i<count;i++){
		const a=i*2.39996,v=sqrt((i+.4)/count);
		const d=direction(a,v);
		const tip=puff(a,v);
		const r=(afro?.0125:.012)*(.78+.48*rand());
		const x=V(cos(a),0,-sin(a)), z=d.clone().cross(x).normalize(),phase=tau*rand();
		const coil=t=>{
			const k=phase+t*(afro?9:8);
			return tip.clone().addScaledVector(d,r*(-1.5+2.25*sin(PI*t*.87)))
				.addScaledVector(x,cos(k)*r*.71)
				.addScaledVector(z,sin(k)*r*.71);
		};
		cluster(coil,r,{steps:7,normal:d,length:.55,light:.10+.105*rand(),
			ring:t=>.09+.91*sin(.5+t*2.34),wisps:1});
		const w=t=>tip.clone().addScaledVector(x,r*cos(phase+9*t))
			.addScaledVector(z,r*sin(phase+9*t)).addScaledVector(d,r*(.61+1.03*sin(PI*t)));
		lock(w,.0046,{steps:8,card:true,normal:d});
	}
}
// Blunt fringe with a long, slightly wavy curtain. The back fans out
// below the ears, clearing the collar when the head is neutral.
function curtain(b,cap,locs){
	const {center,at}=cap,{cluster,rand,noise,lock}=b;
	const n=locs?35:72;
	for(let i=0;i<n;i++){
		const sign=i%2?1:-1;
		const a=sign*(.715+(PI-.71)*((i*13.61803)%n)/n);
		const radial=axis(a),phase=rand()*tau;
		const side=V(cos(a),0,-sin(a));
		const crown=.008+.016*rand();
		const hang=(locs?.153:.221)+(locs?.11:.046)*rand()-.029*Math.max(0,cos(a));
		const r=locs?.0085+.002*rand():.011+.007*rand();
		const path=t=>{
			const h=t*2.03;
			const y=Math.min(1,h);
			const root=at(a,.79*y,.002+crown*sin(PI*y*.85));
			const drop=Math.max(0,h-1);
			root.addScaledVector(radial, (.015+.008*sin(phase))*smooth(h*.88)+.018*drop);
			root.addScaledVector(side,(.006+(locs?.006:0))*t*sin(t*10+phase)+.012*drop*cos(phase));
			root.x+=sign*(locs?.017:.014)*smooth((drop-.34)*2);
			root.y-=drop*hang;
			root.z-=(.013+.065*smooth((drop-.08)*1.53))*Math.max(0,-cos(a))-.024*drop*Math.max(0,cos(a));
			return root;
		};
		cluster(path,r,{steps:16,normal:radial,sides:locs?7:5,roll:locs?2:0,wisps:locs?0:i%3?1:2,
			ring:t=>locs?(.94+.13*sin(53*t+phase))*(1-.85*smooth((t-.93)*17)):.09+1.09*(1-t**7)});
		if(locs){
			const wrap=t=>path(t).addScaledVector(side,.0078*cos(t*72+phase)).addScaledVector(radial,.008*sin(t*72+phase));
			lock(wrap,.0038,{steps:27,card:true,normal:radial});
		}
	}
	for(let i=0;i<(locs?15:29);i++){
		const a=(i/(locs?14:28)-.5)*1.74;
		const h=(locs?.026:.037)+noise()*(locs?.039:.009)+.026*abs(a);
		const p=t=>{
			const point=at(a,Math.min(1,t*1.49),.004+.017*sin(t*2.6));
			point.y-=h*smooth((t-.59)*2.42);
			point.x+=.013*sin(2.7*t)+(locs?.008:.003)*sin(3.14*i*.75)*t;
			point.z+=.012*smooth((t-.59)*2.42);
			return point;
		};
		cluster(p,locs?.012:.0098,{steps:10,normal:axis(a),ring:t=>.08+.96*(1-t**4),wisps:2});
	}
}

function tied(b,cap,id) {
	const {at,center}=cap,{cluster,lock,noise,rand}=b;
	for(const sign of [-1,1]){
		const bun=id===14,plait=id===13;
		const tie=center.clone().add(V(sign*(plait?.073:.071),plait?-.031:.073,plait?-.043:-.032));
		// Comb both halves towards their own tie with a narrow centre part.
		for(let i=0;i<38;i++){
			const a=sign*(i+.2)*PI/38;
			const start=at(a,.986,-.001);
			const height=.007+.007*rand();
			const mid=at(a,.5,height);
			const top=at(a,.14,.007);
			const p=t=>{
				const r=start.clone().lerp(mid,t).lerp(tie,smooth(t*.97));
				if(plait)r.lerp(top,.32*sin(PI*t));
				const v=r.clone().sub(center);
				const d=scale(v,1/.084,1/.11,1/.106).length();
				r.addScaledVector(v.normalize(),(.1*(1-d)+height*.6)*smooth(Math.min(1,6*t,4*(1-t))));
				return r;
			};
			cluster(p,.011,{normal:axis(a),steps:8,length:.26,ring:t=>.54+.48*sin(PI*t)});
		}
		if(bun){
			const c=tie.clone().add(V(.006*sign,.014,0));
			for(let i=0;i<17;i++){
				const u=i/17,phase=tau*u;
				const p=t=>{
					const a=phase+3.6*t;
					const r=.043*sin(PI*t)*(.94+.1*cos(9*t+phase));
					return c.clone().add(V(r*cos(a),-.034*cos(PI*t),r*sin(a)));
				};
				cluster(p,.012,{steps:12,length:.16,ring:t=>.65+.41*sin(PI*t),wisps:2});
			}
		}else{
			const length=plait?.285:.30;
			const base=t=>tie.clone().add(V(sign*((plait?.033:.083)*(1-exp(-6*t))+.019*sin(7*t)*t),
				-length*t+(plait?0:.049)*sin(3.9*t),
				plait?-.012*sin(3*t)+.155*t*t:-.07*sin(t*2.63)-.13*t*t));
			const count=plait?9:17;
			for(let i=0;i<count;i++){
				const phase=tau*(i%3)/3;
				const u=tau*i/count;
				const twist=noise();
				const p=t=>{
					const r=plait?.94*(1-.79*smooth((t-.68)/.205)):.93-.66*t**2;
					const a=u+3*t+twist*sin(7*t);
					const q=phase+22*t;
					const x=plait?.014*sin(q)+.006*sin(u):.027*cos(a)*sin(t*2.74+.1);
					const z=plait?.009*sin(2*q)+.005*cos(u):.021*sin(a)*sin(t*2.74+.1);
					return base(t*(plait?1:.92+.14*twist)).add(V(sign*r*x,0,r*z));
				};
				cluster(p,plait?.0105:.011,{steps:plait?34:15,normal:V(sign,0,0),ring:t=>plait?.04+(.93-.48*smooth((t-.69)*5))*(1-t**18):.03+(1-t**4),wisps:i%2+1});
			}
		}
		// Two loose lengths by each temple.
		for(let i=0;i<3;i++){
			const a=sign*(.84+.056*i);
			const p=t=>at(a,.48+.53*Math.min(1,t*1.87),.005+.009*sin(t*5))
				.add(V(sign*(.032*t+.008*sin(8*t+i)), -(.105+i*.014)*smooth((t-.42)*1.75),.009*t));
			cluster(p,.0044,{normal:axis(a),wisps:3,steps:13});
		}
	}
}

export function haircuts(ctx,name){
	const cap=base(ctx,name==='Kael'?1.82:1.7);
	for(let id=6;id<16;id++){
		const b=brush(ctx,id,cap.center);
		if(id===7||id===9)curls(b,cap,id===7);
		else if(id===10||id===12)curtain(b,cap,id===12);
		else if(id===11||id===13||id===14)tied(b,cap,id);
		else crop(b,cap,id);
		b.finish();
	}
}
