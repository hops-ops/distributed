// Interchangeable everyday layers. Cut these panels on the two actual
// rest bodies. Each named section becomes one draw per surface finish.
import * as T from 'three';
import {V, tau, smooth, bell, mix, sides, ink, ivory, steel, gold, hide, welt, neutral} from '/patterns.mjs';
const {sin,cos,abs,PI}=Math;

function sleeves(k,name,mat,color,pad,kind){
	const {grid,section,arm,strip,seam,ring,cloth,skin,plate}=k;
	for(const side of sides){
		const {at,bind}=arm(side);
		const surface=(a,t,r=0)=>at(a,t,pad+r+.004*bell((t-.4)/.35)+.004*bell((t-1.56)/.25));
		section(name,bind);
		// Cap, sleeve and elbow share weights. The shaped cap tucks under
		// the shoulder seam. The thermal only needs a sleeve below its tee.
		const start=kind===0?.32:-.24;
		const tube=(a,t,r=0)=>{
			const p=surface(a,t,r);
			if(t<.07){
				const q=surface(a+PI,t,r);
				p.lerp(q,.492*(1-smooth((t+.24)/.31)));
			}
			return p;
		};
		grid(mat,color,21,28,(u,v)=>tube(-tau*u,mix(start,1.861,v)),true,
			(u,v)=>.89+.09*sin(29*v+3*sin(tau*u*4))+.018*cos(9*tau*u));
		const elastic=kind===3||kind===5||kind===0;
		const band=(a,v,r)=>surface(a,1.758+.187*v,.005-.011*smooth(v)+r);
		section(name.replace('_Shell','').replace('_Top',''),bind);
		strip(elastic?cloth:mat,elastic?0x28282b:kind===4?0x34496a:0x24202a,21,3,(a,v)=>band(a,v,0));
		if(kind===3){
			for(const v of [.19,.54])strip(cloth,ivory,20,1,(a,u)=>band(a,v+.13*u,.001));
			for(const t of [.49,.62])strip(cloth,0x8b3231,20,1,(a,v)=>surface(a,t+.073*v,.0028));
		}
		if(kind===2||kind===4){
			const line=t=>surface(side*1.39,.16+t*1.54,.002);
			seam(mat,kind===2?0x443a35:0xc59054,.0016,28,line);
			if(kind===2){
				for(let j=0;j<4;j++)strip(skin,0x23242b,16,1,(a,v)=>surface(a,.34+.061*j+.045*v,.0027));
				seam(plate,steel,.002,7,t=>surface(side*.83,1.52+t*.37,.006));
			}
		}
		ring(elastic?cloth:mat,ink,.0025,18,a=>band(a,.99,0));
	}
}

// Leather, varsity cloth, brushed denim, fleece and sleeveless hide.
function jacket(k,id){
	const {grid,chest,seam,ring,piping,trunk,cloth,skin,plate,brass,stud}=k;
	const name='coat_'+id;
	const biker=id===2,bomber=id===3,denim=id===4,hood=id===5,vest=id===6;
	const mat=biker||vest?skin:cloth;
	const trim=denim?0xb2824d:bomber?ivory:0x483a34;
	const hardware=vest?brass:plate, metal=vest?gold:steel;
	const low=hood?.859:vest?.963:denim?.921:.906;
	const gap=h=>{
		const v=smooth((h-1.13)/.30);
		if(biker)return .006+.355*v;
		if(bomber)return .002+.247*v;
		if(denim)return .23+.168*v;
		if(vest)return .34+.123*v;
		return 0;
	};
	const offset=h=>biker?-.159+.122*smooth((h-1.12)/.25):0;
	const hem=a=>low+.006*cos(5*a)+.008*cos(2*a)+(vest?.036*abs(sin(a)):.012*abs(sin(a)));
	const clothAt=(a,h,r=0)=>{
		const fold=sin(17*a+h*7)+.67*sin(a*11-h*9);
		const roll=sin(106*h+1.96*sin(3*a+h*13))*.0042*bell((h-1.02)/.14);
		const tuck=(bomber||hood)?.012*bell((h-1.064)/.092):0;
		const ease=(vest?.014:hood?.018:.016)+.0021*fold+roll+tuck;
		const p=trunk(a,h,ease+r);
		// Drop the shoulder into the sleeve armhole without narrowing
		// the chest panel over the player's chosen shirt.
		p.y+=.023*smooth((h-1.38)/.07)*sin(a)**2;
		return p;
	};
	const opening=(side,h)=>offset(h)+side*gap(h);
	const shell=(u,v,r=0)=>{
		const h=mix(hem(tau*u),1.454,v);
		return clothAt(mix(opening(1,h),tau+opening(-1,h),u),h,r);
	};
	chest(name+'_Shell');
	// Close the top of each shoulder all the way to the neck opening.
	// The outer half meets the sleeve cap as the arm drops from rest.
	const tuck=(u,v)=>{
		const a=mix(opening(1,1.454),tau+opening(-1,1.454),u);
		const edge=clothAt(a,1.454);
		const turn=mix(1.38,tau-1.38,u);
		const n=k.joints.neck.clone().add(V(.088*sin(turn),.035-.032*cos(turn),.011+.088*cos(turn)));
		edge.lerp(n,v);
		edge.y+=.017*sin(PI*v)*(1-.68*Math.max(0,cos(a)));
		return edge;
	};
	grid(mat,neutral,44,5,tuck,hood);
	grid(mat,neutral,48,26,shell,hood,(u,v)=>.865+.046*sin(u*tau*14+v*7)+.061*sin(5*u*tau-v)+.05*sin(7*v));
	// Back yoke and twin seams, visible in third-person play.
	grid(mat,neutral,20,5,(u,v)=>clothAt(PI+(u-.5)*2.45,1.318+.108*v-.052*sin(PI*u),.004));
	chest(name);
	for(const v of [0,.008])seam(mat,trim,.0016,24,u=>clothAt(PI+(u-.5)*2.45,1.318+v-.052*sin(PI*u),.006));
	for(const side of sides)seam(mat,trim,.00145,23,t=>clothAt(PI+side*(.76+.102*sin(PI*t)),mix(low+.025,1.296,t),.003));
	// A distinct waistband, with double tipping on the letter jacket.
	const band=(u,v,r=0)=>shell(u,v*(hood||bomber?.095:.061),.004+r);
	grid(mat,hood?0x202626:bomber?0x302a32:denim?0x384863:ink,48,3,band,hood);
	if(bomber)for(const j of [.24,.64])grid(cloth,ivory,48,1,(u,v)=>band(u,j+v*.106,.002));
	if(!hood)for(const edge of [0,1]){
		seam(mat,trim,.002,46,u=>band(u,edge,.002));
		const path=t=>shell(edge,t,.004);
		seam(mat,ink,.006,28,path);
		if(!denim)seam(hardware,metal,.0026,28,t=>shell(edge,t,.009));
		if(biker||bomber)stud(shell(edge,.58,.016),[.004,.017,.004],plate,steel);
	}
	for(const side of sides){
		// Folded lapels with a bright snap, a tipped knit collar, or shearling.
		if(biker||vest||denim){
			const collar=(u,v,r=0)=>{
				const h=mix(denim?1.39-.084*u:1.192+.111*u,1.446-.034*u,v);
				const a=opening(side,h)+side*(.018+u*(.48+.077*v));
				return clothAt(a,h,.007+.007*(1-u)+.007*v+r);
			};
			grid(denim?cloth:skin,denim?0xe3d2b5:0x343237,8,8,collar);
			seam(mat,denim?0xcbb897:ink,.0034,8,u=>collar(u,0,.002));
			seam(mat,denim?0xcbb897:ink,.0034,9,v=>collar(0,v,.002));
			if(biker||vest){
				const notch=(u,v)=>{
					const a=opening(side,1.406)+side*(.1+.81*u);
					return clothAt(a,1.373+.069*v-.034*sin(u*PI),.036-.023*v);
				};
				grid(skin,0x393437,6,3,notch);
				seam(skin,ink,.0024,8,t=>notch(t,0));
			}
			if(!denim)stud(collar(.22,.23,.005),[.008,.008,.004],hardware,metal);
		}
		// Slash pockets are pitched toward the hand, with a raised welt.
		if(!hood){
			const pocket=(u,v)=>clothAt(side*(.5+.56*u),low+.103+.09*u+.019*v,.008+.005*v);
			grid(mat,denim?0x3c4b65:ink,8,2,pocket);
			seam(biker?plate:mat,biker?steel:trim,.002,8,t=>pocket(t,1));
			if(biker)stud(pocket(.91,1),[.004,.013,.005],plate,steel);
		}
		if(denim||vest){
			const flap=(u,v)=>clothAt(side*(.445+.493*u),1.203+.049*v-.018*sin(u*PI),.009+.006*(1-v));
			grid(mat,vest?0x3c2e2a:0x40516c,6,3,flap);
			seam(mat,trim,.002,7,t=>flap(t,0));
			stud(flap(.5,.44),.006,brass,gold);
		}
		if(denim&&side===1)for(let j=0;j<6;j++){
			const h=.952+j*.074;
			stud(clothAt(opening(side,h)+side*.066,h,.012),.0065,brass,gold);
		}
	}
	// Build the collar from the neck socket so a hood never rises with
	// the head joint as the player looks around.
	const neck=k.joints.neck;
	const rim=(a,t,h=0)=>{
		const r=(denim?.101:bomber?.088:hood?.121:.087)+.006*sin(PI*t)+h;
		return neck.clone().add(V(r*sin(a),.027+.048*t-(.012+.025*t)*cos(a),.011+r*cos(a)));
	};
	const collarMat=denim?cloth:mat;
	const collar=(u,v)=>rim(mix(1.36,tau-1.36,u),v);
	grid(collarMat,denim?0xdecaaa:bomber?0x2b2730:ink,30,4,collar);
	seam(collarMat,bomber?ivory:denim?0xe8d9c4:0x393036,denim?.008:.0038,32,t=>collar(t,.88));
	if(hood){
		chest(name+'_Shell');
		const cowl=(u,v)=>{
			const a=mix(.38,tau-.38,u);
			const r=.136+.049*sin(PI*v)+.013*sin(a*4)*v;
			const drop=(.155-.109*cos(a))*(1-v);
			return neck.clone().add(V(r*sin(a),.063-drop-.024*cos(a),-.034+r*cos(a)-.066*(1-v)));
		};
		grid(cloth,neutral,36,10,cowl);
		chest(name);
		seam(cloth,0x313739,.008,34,u=>cowl(u,.92));
		for(const side of sides){
			const lace=t=>clothAt(side*(.147+.04*sin(5*t+side)),1.393-(.161+side*.02)*t,.026);
			piping(cloth,ivory,.004,12,lace);
			stud(lace(1),[.004,.011,.004],plate,steel);
		}
		const pocket=(u,v)=>clothAt((u-.5)*(1.79-.67*v),.957+v*.146,.009+.009*sin(PI*v));
		chest(name+'_Shell');
		grid(cloth,neutral,14,6,pocket);
		chest(name);
		for(const u of [0,1])seam(cloth,ink,.0038,9,t=>pocket(u,t));
	}
	if(bomber){
		// Cut felt star patch, with a contrasting border.
		const patch=(a,t)=>{
			const r=(.034+.011*cos(5*a))*(.021+t);
			return clothAt(.506+r/.193*sin(a),1.263+r*cos(a),.012);
		};
		grid(cloth,ivory,30,1,(u,v)=>patch(tau*u,v),true);
		ring(cloth,0xdbb36a,.0034,30,a=>patch(a,1));
	}
	if(!vest)sleeves(k,name+(bomber?'':'_Shell'),bomber?skin:mat,bomber?0xe1d6be:neutral,hood?.023:.016,id);
}

export function streetwear(k){for(let i=2;i<=6;i++)jacket(k,i);
linings(k);
trousers(k);
tops(k);
}

// Use the same seam allowances as the jacket, leaving a separate layer of
// dyed jersey under each opening. An exposed tee keeps its looser drape.
function linings(k){
	const {chest,section,grid,arm,seam,cloth,trunk}=k;
	chest('Liner_Top');
	const panel=(u,v,r=0)=>{
		const a=(u-.5)*1.96;
		const h=mix(.965,1.457-.058*cos(a*2.16),v);
		return trunk(a,h,.003+r);
	};
	grid(cloth,ivory,20,17,panel);
	seam(cloth,ivory,.005,20,t=>panel(t,1,.002));
	for(const side of sides){
		const {bind,at}=arm(side);
		section('VestSleeve_Top',bind);
		const cap=(a,t)=>{
			const p=at(a,t,.007);
			if(t<.125)p.lerp(at(a+PI,t,.007),.49*(1-smooth((t+.22)/.345)));
			return p;
		};
		grid(cloth,ivory,24,11,(u,v)=>cap(-tau*u,mix(-.22,.612,v)),true);
		seam(cloth,ivory,.003,24,t=>cap(t*tau,.6));
	}
}

// The same continuous trouser block is cut at two hem heights. The upper
// leg curves meet at the rise. Leave an overlap inside a tall boot and
// share its measurements with the pockets, quilted knees and ankle zips.
function trousers(k){
	const {grid,section,measure,legBind,seam,stud,cloth,skin,plate,brass,thigh}=k;
	for(const side of sides){
		const leg=thigh(side);
		const cut=(u,h,pad=0,tucked=false)=>{
			const [lo,hi,cz,rz,y]=measure(h);
			const a=tau*u;
			const t=smooth((h-.714)/.105);
			const x=mix(lo+(hi-lo)*(.5-.5*cos(a)),hi*sin(PI*u),t);
			const q=mix(sin(a),Math.sign(cos(PI*u))*abs(cos(PI*u))**.85,t);
			const angle=h+.021*cos(a)*side+.014*sin(2*a+h*17);
			const fold=.004*bell((h-.16)/.07)*sin(140*angle)
				+.0054*bell((h-.46)/.081)*sin(108*angle+sin(2*a+h*44))
				+.003*bell((h-.71)/.062)*sin(114*angle+sin(a*2.5))
				+.0024*sin(6*a+14*h+side);
			const taper=tucked?.019*smooth((.445-h)/.05):0;
			const excess=(.005+fold+pad-taper)*smooth(x/.012);
			return V(side*(x+excess*mix(-cos(a),sin(PI*u),t)),y,
				cz+(rz+excess)*q*(1+.215*bell((h-.767)/.041)*sin(a)**2));
		};
		for(const tall of [false,true]){
			const hem=tall?.349:.109;
			section(tall?'Trousers_tucked':'Trousers',legBind);
			const at=(u,h,p)=>cut(side>0?1-u:u,h,p,tall);
			grid(skin,neutral,23,38,(u,v)=>at(u,mix(hem,.982,v)),false,
				(u,v)=>.86+.085*sin(9*tau*u+v*6)+.065*sin(v*29));
			grid(skin,neutral,23,2,(u,v)=>at(u,.944+v*.038,.003));
			const back=(u,v)=>at((side>0?.139:.681)+.18*u,.804+.109*v+.013*abs(u-.5),.0052);
			grid(skin,neutral,6,5,back);
			seam(skin,neutral,.002,8,u=>back(u,1));
		}
		section('legs_3',legBind);
		const knee=(u,v)=>leg((u-.5)*2.16,.405+.119*v+.013*cos(2*PI*u),.012+.005*sin(v*PI));
		grid(skin,0x222128,10,7,knee);
		for(let j=0;j<6;j++)seam(skin,0x403c40,.0031,10,u=>knee(u,.14+j*.132));
		const zip=t=>cut(.326+t*.067,.789+.073*t,.011);
		seam(skin,ink,.005,6,zip);
		seam(plate,steel,.0023,6,t=>zip(t).add(V(.003*side,0,.004)));
		stud(zip(.03),[.004,.013,.005],plate,steel);
		section('legs_3_Hem',legBind);
		seam(plate,steel,.002,10,t=>leg(1.23,.124+.148*t,.009));
		// Gusseted cargo pocket with folded flap, pleat and brass fastener.
		section('legs_4_Bottom',legBind);
		const pocket=(u,v,r=0)=>leg(.64+1.62*u,.557+.165*v,
			.012+.024*Math.min(1,13*u,13*(1-u),11*v,11*(1-v))+.004*cos(PI*u*6)+r);
		grid(cloth,neutral,10,9,pocket);
		const lid=(u,v)=>pocket(.03+.94*u,.61+.355*v+.036*abs(u-.5),.003+.01*(1-v));
		grid(cloth,neutral,10,4,lid);
		section('legs_4',legBind);
		seam(cloth,0x33362a,.0026,12,u=>lid(u,0));
		for(const u of [.26,.74])stud(lid(u,.32,.012),.006,brass,gold);
		const tab=t=>cut(.428,.53+.195*t,.012);
		seam(skin,0x403832,.008,8,tab);
		// Twin tape tracks and a compression cuff for track bottoms.
		for(const [lo,hi,suffix] of [[.411,.915,''],[.116,.411,'_Hem']]){
			section('legs_5'+suffix,legBind);
			for(const j of [0,1]){
				const line=(u,v)=>cut(.466+.037*j+.02*u,mix(lo,hi,v),.009);
				grid(cloth,ivory,2,Math.ceil(45*(hi-lo)),line);
			}
		}
		grid(cloth,0x242732,21,3,(u,v)=>leg(tau*u,.109+.052*v,.011),true);
		// Surf shorts have their own contrast piping and diagonal side panels.
		section('legs_6',legBind);
		const field=(u,v,r=0)=>leg(.625+1.51*u,.556+v*.182+.029*sin(2.66*u),.019+r);
		grid(cloth,0x277e88,9,6,field);
		for(const [j,color] of [0xe6c487,0xe17854,ivory].entries())
			grid(cloth,color,9,1,(u,v)=>field(u,.15+j*.134+.102*v+.107*u,.004));
		seam(cloth,ivory,.0032,10,u=>field(u,.03,.004));
	}
}


// Print in rest space by intersecting the actual front of the jersey.
// The shape follows its cloth, including the two different chest profiles.
function tops(k) {
	const {grid,strip,section,chest,seam,stud,cloth,plate,ring,trunk}=k;
	chest('shirt_3_Top');
	const neck=k.joints.neck;
	const at=(a,v,r=0)=>{
		const r0=.086-.014*v+r;
		return neck.clone().add(V(r0*sin(a),.009+.068*v-.038*cos(a),.019+r0*cos(a)));
	};
	strip(cloth,ivory,28,5,(a,v)=>at(a,v));
	ring(cloth,ivory,.0037,30,a=>at(a,1));
	chest('shirt_4');
	grid(cloth,0x2e3542,32,4,(u,v)=>at(mix(.23,tau-.23,u),.12+.74*v,.01));
	for(const side of sides){
		const wing=(u,v)=>{
			const p=at(side*(.22+.93*u),.56,.018);
			return p.lerp(trunk(side*(.135+.42*u),1.331+.048*u,.016),v*(1-.76*u));
		};
		grid(cloth,0x29333d,6,5,wing);
		seam(cloth,0xbf7042,.003,8,u=>wing(u,1));
	}
	const tee=new T.Mesh(k.ctx.group.getObjectByName('Crew neck T-shirt').geometry,new T.MeshBasicMaterial({side:T.DoubleSide}));
	const print=(x,h,r=.006)=>{
		const ray=new T.Raycaster(V(x,k.Y(h),.43),V(0,0,-1));
		const q=ray.intersectObject(tee)[0];
		const p=q?q.point:trunk(x/.19,h,.018);
		p.z+=r;
		return p;
	};
	chest('shirt_4_Front');
	grid(cloth,0x3e4950,3,10,(u,v)=>print(.028*(u-.5),1.225+.103*v));
	for(let i=0;i<3;i++)stud(print(0,1.246+.032*i,.01),.005,plate,ivory);
	// Original sunset and chevron motif. All five colors are vertex
	// attributes. It adds no new texture downloads.
	chest('shirt_5_Front');
	const sun=[0xad3d32,0xc04d37,0xcf6242,0xdb7841,0xe89d53,0xe2b25d,0xf0c981];
	for(const [i,color] of sun.entries()){
		grid(cloth,color,11,2,(u,v)=>{
			const y=-.024+(i+v*.8)*.0118;
			return print((2*u-1)*Math.sqrt(Math.max(0,.059**2-y*y)),1.222+y);
		});
	}
	for(const side of sides){
		grid(cloth,0x243444,9,2,(u,v)=>print(side*.079*u,1.153+.068*u+.03*v,.01));
		grid(cloth,0x3b8a88,9,2,(u,v)=>print(side*.059*u,1.126+.049*u+.013*v,.011));
	}
	tee.material.dispose();
}
