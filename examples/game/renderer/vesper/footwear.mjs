// Each last follows the individual heel-to-toe axis. The closed foot
// pivots at the ankle. Tall uppers transition to the calf above that.
import {last} from '/src/denim.js';
import { V, tau, sides, prefix, smooth, mix, power, ink, ivory, gold, steel } from '/patterns.mjs';
const {sin,cos,abs,PI}=Math;

export function footwear(k){
	for(let id=3;id<=7;id++)for(const side of sides)shoe(k,id,side);
}

function shoe(k,id,side) {
	const {joints,grid,section,ring,seam,strip,stud,skin,plate,brass,cloth}=k;
	const name='feet_'+id;
	const foot=prefix(side)+'foot', shin=prefix(side)+'knee';
	const heel=joints[foot],toe=joints[prefix(side)+'toe_base'];
	const forward=toe.clone().sub(heel).setY(0);
	const size=forward.length()/.134;
	forward.normalize();
	const right=V(forward.z,0,-forward.x);
	const high=id===3,skate=id===4,work=id===5,moto=id===6,hike=id===7;
	const boot=work||moto||hike;
	const gum=0x9b6441, wax=0xb6763d, black=0x222329, rust=0xaa433a;
	const vamp=high?ivory:skate?0x2e2c30:work?wax:moto?0x24232b:0x56594f;
	const tongue=high?rust:work?0x986134:0x323135;
	const toeCap=high?rust:skate?black:work?0xca8a4d:moto?0x33333b:0x2d3031;
	const mid=high?ivory:skate?0xb77d4d:work?0x68422b:moto?0x363339:0xd1b993;
	const outsole=high?0x6e2829:skate?0x805335:0x1d1d22;
	const lace=work?0xf4c55c:hike?0xf18a46:ivory;
	const length=high?.176:work?.224:hike?.173:moto?.381:.119;
	const width=boot?1.105:skate?1.075:1.035;
	const rise=work?.008:moto?.006:hike?.008:0;
	const bind=p=>[foot,shin,smooth((p.y-heel.y-.022)/.105)];
	section(name,foot);
	const at=(a,t,pad=0,y=0)=>{
		const i=Math.min(18,Math.floor(t));
		const [h,w,d,z]=last[i].map((n,j)=>mix(n,last[i+1][j],t-i));
		const along=power(cos(a),boot?.57:.68);
		const x=((w*width*(1+.131*along)+pad)*power(sin(a),skate?.76:.8))*size;
		const f=(z+(d+pad+(boot?.004:0))*along)*size;
		const lift=(boot?.006:.008)*Math.max(0,along)**12+.002*Math.max(0,-along)**11;
		const top=skate?-.012*smooth((t-10)/6):0;
		return heel.clone().setY((h+lift+top+y+rise*smooth(t/4))*heel.y/.079)
			.addScaledVector(forward,f).addScaledVector(right,x);
	};
	const surface=(color,lo,hi,steps,mat=skin,shade)=>grid(mat,color,26,steps,(u,v)=>at(u*tau,mix(lo,hi,v)),true,shade);
	grid(skin,outsole,26,1,(u,v)=>at(u*tau,0).lerp(heel.clone().setY(.001),v*.997),true);
	surface(outsole,0,2,2);
	surface(mid,2,5,3);
	surface(boot?ink:ivory,5,6,1);
	surface(vamp,6,16,9,hike||skate?cloth:skin,(u,v)=>.89+.09*cos(13*v+4*sin(tau*u)));
	// Raised welt around the sole and a wraparound heel reinforcement.
	ring(skin,high?0x642421:boot?0x322c2c:0xe3be8f,.00165,30,a=>at(a,4,.001));
	const cap=(u,v)=>at((u-.5)*(1.86-.27*v),6+v*(3.35+.86*sin(PI*u)),.0026);
	grid(skin,toeCap,13,4,cap);
	seam(skin,work?0xf1c279:boot?0x59565a:ivory,.0017,15,t=>cap(t,.96));
	const counter=(u,v)=>at(PI+(u-.5)*(1.93-.43*v),6+v*8.7,.002);
	grid(skin,toeCap,11,4,counter);
	seam(skin,ink,.00185,12,t=>counter(t,1));
	if(boot){
		// Separated rectangular lugs at the waist, heel and forefoot.
		for(let n=0;n<20;n++){
			const tread=(u,v)=>at(tau*(n+.7*u)/20,.35+1.95*v,.003,.0006);
			grid(skin,0x28272c,2,1,tread);
		}
	}
	for(const flank of sides){
		const panel=(u,v)=>at(flank*(.67+.94*u+.46*v),6.5+v*(4+3*u),.0031);
		if(high||skate){
			// Contrast inlays, cut from the sidewall.
			grid(skin,high?rust:0x16171b,7,3,panel);
			const stripe=(u,v)=>at(flank*(.9+1.42*u),7.5+3.9*u+v*1.73+.76*sin(tau*u),.0056);
			grid(skin,ivory,11,2,stripe);
			if(high)seam(skin,black,.0018,11,t=>stripe(t,0));
		}else if(hike||work){
			grid(skin,hike?0x7d6246:0xc98948,8,4,panel);
			seam(skin,hike?0xe19f66:0xe3b466,.002,8,t=>panel(t,.98));
			if(hike)for(let n=0;n<3;n++)grid(skin,n===1?0xc57240:0x363b42,2,5,
				(u,v)=>at(flank*(.86+n*.37+.16*u+.33*v),6.4+v*6.56,.006));
		}
	}
	section(name,bind);
	// Continue the last to the lacing, then the actual leg profile.
	// Boots can bend at the ankle without opening the top of the foot.
	const shaft=(a,v,r=0)=>{
		const bottom=at(a,15.94);
		const height=length*heel.y/.079;
		const y=mix(bottom.y,height,v);
		const t=(y-heel.y)/(joints[shin].y-heel.y);
		const anchor=heel.clone().lerp(joints[shin],t);
		const flare=moto?.023*smooth(v*1.35):.001;
		const w=(work?.051:high?.045:hike?.047:.049)+flare;
		const z=(moto?.061:.055)+flare+(.003*sin(4*a+8*v))+.002*cos(27*v);
		const pt=anchor.addScaledVector(right,w*size*sin(a)).addScaledVector(forward,z*size*cos(a));
		return bottom.lerp(pt,smooth(v*2.8)).setY(y).addScaledVector(forward,r*cos(a)).addScaledVector(right,r*sin(a));
	};
	if(!skate){
		const segments=moto?15:5;
		strip(skin,vamp,25,segments,shaft);
		strip(skin,high?rust:black,24,3,(a,t)=>shaft(a,.79+.212*t,.004+.006*sin(PI*t)));
		ring(skin,boot?0x30292a:ivory,.0054,24,a=>shaft(a,1,.004));
		const loop=(u,t)=>shaft(PI+(u-.5)*.36,.47+.69*t,.004+.013*sin(PI*t));
		grid(skin,hike?0xc37745:high?rust:0x453a32,3,5,loop);
	}
	const collar=(a,u)=>{
		const p=skate?at(a,16):shaft(a,1);
		const q=p.clone().lerp(heel.clone().lerp(joints[shin],.2),.46);
		return p.lerp(q.setY(p.y-.018),u);
	};
	strip(skin,0x212225,24,2,collar);
	if(!moto){
		const laceAt=(a,u,pad=0)=>{
			const t=skate?5.82*u:(high||hike?8.84:11.1)*u;
			return t<=6?at(a,10+t,pad):shaft(a,(t-6)/(work?6.04:3.52),pad);
		};
		grid(skin,tongue,7,9,(u,v)=>laceAt(.94*(u-.5),v,.003));
		for(const flank of sides)grid(skin,skate?black:toeCap,3,9,(u,v)=>laceAt(flank*(.28+.25*u),v,.005));
		const count=skate?5:high||work?8:7;
		for(let i=0;i<count;i++){
			const v=i/(count-.6);
			for(const flank of sides){
				const eye=laceAt(flank*.388,v,.007);
				if(work||hike)stud(eye,.0044,brass,work?gold:steel);
				const cross=t=>laceAt(flank*.388*(1-2*t),v+.076*t,.009+.002*sin(t*PI)+(flank+1)*.0008);
				seam(skin,lace,boot?.0026:.003,5,cross);
			}
		}
	}else{
		const shinGuard=(u,v)=>shaft((u-.5)*(1.87-.25*v),.24+.71*v,.006);
		grid(skin,0x303037,10,9,shinGuard);
		for(const t of [.11,.28,.71,.88]){
			const belt=(a,v)=>shaft(a,t+.072*v,.009);
			strip(skin,ink,22,2,belt);
			const buckle=(u,v)=>shaft(side*(.73+.5*u),t+.008+.064*v,.014);
			grid(plate,steel,5,2,buckle);
			stud(buckle(.5,.5),.005,plate,ink);
		}
		for(let j=0;j<5;j++)seam(skin,0x555154,.003,9,t=>shinGuard(t,.23+.089*j));
		// Raised instep guard and sidelong ankle zipper.
		grid(skin,0x39393e,10,6,(u,v)=>at((u-.5)*1.61,9.55+6.44*v,.005));
		seam(plate,steel,.0014,12,t=>shaft(side*1.63,.29+.62*t,.012));
	}
}
