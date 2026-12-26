// Original fitted props for the Vesper collection. These mounts use the same
// grip and forearm axes as the starter weapons, including on the shorter rig.
import * as T from 'three';
import { mergeVertices } from 'three/addons/utils/BufferGeometryUtils.js';
import { forge } from '/src/arms.js';
import { V, tau, mix, power, sides, ink, gold, steel, ivory, hide, welt } from '/patterns.mjs';

const { sin, cos, PI, abs, max } = Math;
const charcoal=0x303741, patina=0x26726e, edge=0xe5dabd, gunmetal=0x53636c, brass=0xc69555;
const delta=(a,b)=>a.clone().sub(b);

function mount(ctx,slot,id,bone,origin,x,y,z){
	const name=slot+'_'+id;
	const {add,finish}=forge(ctx,name,bone,origin,x,y,z);
	// forge emits non-indexed triangle soup. Only weld neighbours that also
	// agree on the normal, material colour and all their joint influences.
	return {
		add,
		finish(){
			finish();
			for(const suffix of ['_Metal','_Leather']){
				const m=ctx.group.getObjectByName(name+suffix);
				if(!m)continue;
				m.userData.slot=slot;
				const old=m.geometry;
				m.geometry=mergeVertices(old,1e-6);
				old.dispose();
			}
		}
	};
}

function plate(points,thickness,bevel){
	const outline=new T.Shape(points.map(([x,y])=>new T.Vector2(x,y)));
	outline.closePath();
	return new T.ExtrudeGeometry(outline,{depth:thickness,bevelEnabled:true,bevelSegments:1,bevelThickness:bevel,bevelSize:bevel})
		.translate(0,0,-thickness*.5);
}

function weapons(k){
	const j=k.joints;
	const x=delta(j.right_hand_middle_1,j.right_hand).normalize();
	const y=delta(j.right_hand_index_1,j.right_hand_pinky_1).projectOnPlane(x).normalize();
	const z=x.clone().cross(y);
	const p=j.right_hand.clone().addScaledVector(x,.071).addScaledVector(z,-.034);
	for(const id of [2,3,4,5]){
		const {add,finish}=mount(k.ctx,'sword',id,'right_hand',p,x,y,z);
		const ring=(r,length,h,color,mat=0,top=r)=>add(new T.CylinderGeometry(top,r,length,10),color,0,h,0,0,mat);
		const saber=id===2,axe=id===3,hammer=id===4;
		const stem=saber?.092:axe?.694:hammer?.61:.593;
		const wood=axe?0x8e543b:hammer?0x493335:ink;
		const trim=hammer?steel:brass;
		ring(.016,stem+.157,(stem-.157)/2,wood,1,.019);
		ring(.019,.213,-.027,welt,1);
		const winding=Array.from({length:57},(_,i)=>V(.019*sin(i*PI/4),-.119+i*.00335,.019*cos(i*PI/4)));
		add(new T.TubeGeometry(new T.CatmullRomCurve3(winding),56,.0021,4,false),wood,0,0,0,0,1);
		ring(.024,.018,-.135,trim);
		ring(.023,.018,.082,trim);
		ring(.026,.037,-.16,gunmetal,0,.022);
		ring(.018,.011,-.182,trim);
		if(saber){
			// The sharpened outer edge follows the curve of the fuller.
			const path=(t,offset=0)=>V(-.103*t**2+offset,.102+t*.797,0);
			const blade=[];
			for(let i=0;i<=12;i++)blade.push(path(i/12,-.022).toArray());
			blade.push([-.133,.939],[-.080,.896]);
			for(let i=11;i>=0;i--)blade.push(path(i/12,.020+.008*sin(PI*i/12)).toArray());
			add(plate(blade,.004,.0055),steel);
			for(const sign of sides){
				const channel=Array.from({length:8},(_,i)=>path(i/8,.006).setZ(sign*.00725));
				add(new T.TubeGeometry(new T.CatmullRomCurve3(channel),10,.0024,4,false),gunmetal);
			}
			// Swept basket and finger bow.
			const guard=new T.CatmullRomCurve3([V(-.125,.130,0),V(-.084,.09,0),V(.039,.106,0),V(.103,.087,0),V(.112,-.024,0),V(.067,-.11,0),V(.01,-.145,0)]);
			add(new T.TubeGeometry(guard,19,.011,7,false),gold);
			ring(.062,.014,.095,trim,0,.051);
			ring(.031,.06,.128,gunmetal,0,.029);
			ring(.032,.01,.164,gold);
			add(new T.OctahedronGeometry(.025).scale(.78,1,.8),patina,0,-.165);
		}else if(axe){
			// Broad bearded edge with a small opposing pick.
			const beard=[[.018,.078],[.098,.087],[.161,.126],[.183,.077],[.194,.022],[.191,-.054],[.173,-.105],[.142,-.151],[.091,-.19],[.092,-.138],[.118,-.074],[.075,-.03],[.014,-.027]];
			add(plate(beard,.008,.012),steel,0,.615);
			add(plate([[.014,.072],[.104,.081],[.154,.11],[.167,.047],[.169,-.02],[.155,-.085],[.115,-.143],[.13,-.077],[.083,-.014],[.013,-.018]],.031,.004),gunmetal,0,.615);
			add(plate([[-.014,.072],[-.094,.052],[-.147,-.031],[-.074,-.001],[-.011,-.024]],.019,.007),charcoal,0,.615);
			ring(.035,.175,.621,gunmetal);
			for(const h of [.294,.48,.546,.685])ring(.035,.015,h,trim);
			ring(.026,.18,.390,welt,1);
			for(const s of sides){
				add(new T.OctahedronGeometry(.032).scale(.9,.94,.29),trim,.111,.65,s*.021);
				add(new T.OctahedronGeometry(.014).scale(1,1,.32),charcoal,.111,.65,s*.03);
			}
		}else if(hammer){
			ring(.026,.208,.404,charcoal);
			for(const h of [.205,.299,.329,.456,.484])ring(.028,.015,h,trim);
			add(plate([[-.093,.051],[-.063,.073],[.063,.073],[.093,.051],[.093,-.051],[.064,-.073],[-.064,-.073],[-.093,-.051]],.098,.012),gunmetal,0,.573);
			for(const s of sides){
				add(new T.CylinderGeometry(.096,.096,.064,8).rotateX(PI/8),charcoal,.123*s,.573,0,PI/2);
				add(new T.CylinderGeometry(.096,.096,.018,8).rotateX(PI/8),brass,.101*s,.573,0,PI/2);
				add(new T.CylinderGeometry(.084,.084,.013,8).rotateX(PI/8),steel,.157*s,.573,0,PI/2);
				add(new T.BoxGeometry(.024,.15,.135),brass,.049*s,.573);
				add(new T.OctahedronGeometry(.045).scale(.8,1,.36),patina,0,.573,.066*s);
			}
			ring(.039,.015,.662,brass);
		}else{
			ring(.024,.364,.301,gunmetal);
			for(const h of [.211,.433,.463,.626]) ring(.034,.017,h,gold);
			ring(.044,.118,.551,charcoal);
			for(let i=0;i<6;i++){
				const a=i*tau/6;
				add(plate([[.023,.173],[.076,.125],[.104,.036],[.094,-.008],[.022,-.058]],.008,.006).rotateY(a),steel,0,.497);
			}
			ring(.034,.078,.691,brass,0,.002);
		}
		finish();
	}
}

function shields(k){
	const j=k.joints;
	const y=delta(j.left_hand,j.left_elbow).normalize();
	const z=y.clone().cross(delta(j.left_elbow,j.left_arm)).normalize();
	const x=y.clone().cross(z);
	for(const id of [2,3]){
		const buckler=id===3;
		const depth=buckler?.118:.157;
		const p=j.left_elbow.clone().lerp(j.left_hand,buckler?.77:.57).addScaledVector(z,depth);
		const {add,finish}=mount(k.ctx,'shield',id,'left_elbow',p,x,y,z);
		const disk=(r,width,h,color)=>add(new T.CylinderGeometry(r,r,width,24).rotateX(PI/2),color,0,0,h);
		if(buckler){
			disk(.177,.024,0,charcoal);
			for(const r of [.168,.09])add(new T.TorusGeometry(r,.009,6,28),steel,0,0,.015);
			for(let i=0;i<10;i++){
				const a=tau*i/10;
				add(new T.OctahedronGeometry(.014).scale(1,1,.75),gold,.136*cos(a),.136*sin(a),.014);
			}
			add(new T.SphereGeometry(.078,16,8,0,tau,0,PI/2).rotateX(PI/2).scale(1,1,.82),steel,0,0,.018);
			disk(.039,.009,.077,brass);
		}else{
			const shape=[[0,.329],[.214,.258],[.229,.154],[.215,.02],[.181,-.127],[.107,-.278],[0,-.409],[-.107,-.278],[-.181,-.127],[-.215,.02],[-.229,.154],[-.214,.258]];
			// The forearm +Y axis points toward the fingers. The taper follows it.
const panel=(f,h,color)=>add(plate(shape.map(([a,b])=>[a*f,-b*f]),.012,.006),color,0,0,h);
			panel(1,0,gunmetal);
			panel(.972,.012,brass);
			panel(.93,.018,0x244154);
			// Split swallowtail and a raised, riveted boss.
			for(const s of sides){
				add(plate([[.011*s,.139],[.163*s,.23],[.072*s,.093],[.163*s,.117],[.059*s,-.026],[.097*s,-.098],[.015*s,-.251]],.004,.002),gold,0,0,.032,PI);
				for(const [u,v] of shape.slice(1,6)) add(new T.OctahedronGeometry(.01),edge,u*.957*s,-v*.958,.023);
			}
			disk(.062,.02,.036,gunmetal);
			add(new T.OctahedronGeometry(.045).scale(.94,1.26,.5),gold,0,0,.052);
		}
		for(const s of sides){
			add(new T.BoxGeometry(.128,.039,.022),hide,0,s*.058,-.027,0,1);
			for(const side of sides)add(new T.BoxGeometry(.018,.035,depth-.045),welt,.056*side,.058*s,-(depth-.02)/2,0,1);
		}
		finish();
	}
}

// Frame placement follows each eye socket. The lenses bow away from the
// cornea and wrap toward the temples. The nose bridge sits farther forward.
function eyewear(k){
	const {grid,section,seam,ring,stud,plate,brass:metal}=k;
	const eye=k.joints.left_eye.clone().lerp(k.joints.right_eye,.5);
	const fit=(x,y,z)=>eye.clone().add(V(x,y,z));
	for(const id of [1,2,3]){
		const aviator=id===1, visor=id===3, round=id===2;
		const name='glasses_'+id, trim=visor?gunmetal:aviator?steel:gold;
		const mat=round?metal:plate;
		section(name,'head');
		for(const side of sides){
			const hinge=visor?.071:aviator?.0655:.0617;
            const temple=t=>fit(side*(hinge+(.081-hinge)*(1-(1-t)**4)),.003-.002*t-.013*t**6,(visor?.007:.019)-.125*t);
			seam(mat,trim,visor?.005:.0023,7,temple);
			stud(temple(0),visor?[.007,.01,.009]:.004,mat,trim);
			if(visor)continue;
			const lens=(a,r=1)=>{
				const x=.036+(round?.026:.031)*r*sin(a);
				const y=round?.025*r*cos(a):.021*r*cos(a)-.003+.0035*r*sin(a)*(cos(a)-1);
				return fit(side*x,y,.033-.016*(x/.069)**2+.002*(1-r*r));
			};
			ring(mat,trim,.00195,24,lens);
			section(name+'_Lens','head');
			grid(plate,aviator?0x172431:0x3e4238,24,3,(u,v)=>lens(u*tau*side,.001+.999*v),true,
				(u,v)=>.84+.32*cos(tau*u)*v);
			section(name,'head');
		}
		if(visor){
			const screen=(u,v)=>{
				const s=2*u-1;
				return fit(.075*s,mix(-.023+.019*(1-abs(s))**8+.013*s**4,.02-.009*s**4,v),.042-.038*s*s+.003*sin(PI*v));
			};
			grid(plate,0x142735,24,5,screen);
			for(const v of [0,1])seam(plate,gunmetal,.0031,22,t=>screen(t,v));
			section(name+'_Glow','head');
			grid(plate,0x58eeec,22,1,(u,v)=>screen(u,.395+.101*v).add(V(0,0,.0015)));
		}else{
			seam(mat,trim,.002,10,t=>fit(.014*(2*t-1),.004+.007*sin(t*PI),.032+.005*sin(t*PI)));
			if(aviator)seam(plate,steel,.00155,8,t=>fit(.054*(2*t-1),.017+.002*sin(t*PI),.03+.007*sin(t*PI)));
		}
	}
}

function necklaces(k){
	const {chest,section,trunk,Y,grid,seam,stud,ring,brass,cloth,plate}=k;
	for(const close of [false,true]){
    const ease=close?.006:.024;
    chest('neck_2'+(close?'_Light':''));
	// Each half of the curb chain runs from the clasp to a bronze sun.
	for(const side of sides){
		const chain=t=>{
			const h=1.422-.2*t+.016*sin(t*PI);
			const p=trunk(side*.413*(1-t),h,ease);
			p.z-=(.029+ease)*(1-t)**8;
			return p;
		};
		seam(brass,gold,.0036,21,chain);
		for(let i=1;i<=11;i++) stud(chain(i/12),[.0039,.0043,.0038],brass,edge);
	}
	const token=trunk(0,1.193,ease+.008);
	const circle=a=>token.clone().add(V(.032*sin(a),.032*cos(a),0));
	stud(token,[.033,.033,.009],brass,gold);
	ring(brass,edge,.0022,20,circle);
	stud(token.clone().add(V(0,0,.007)),[.022,.022,.005],plate,patina);
	stud(token.clone().add(V(0,0,.011)),[.008,.014,.004],brass,edge);
	}
section('neck_3','spine_3');
	const gaiter=(a,t)=>{
		const f=max(0,cos(a)),drape=.004*sin(5*a+12*t)+.005*cos(22*t+4*sin(a*2));
		const r=.092+.055*(1-t)**2+.012*sin(PI*t)+drape;
		return V(r*sin(a),Y(1.391+t*.123-.094*f**3*(1-t)+.009*sin(3*a+t*4)),(r+.026*(1-t))*cos(a)-.012*(1-t)+.018*t);
	};
	grid(cloth,0x354448,32,11,(u,v)=>gaiter(tau*u,v),true,(u,v)=>.86+.16*sin(22*v+4*sin(2*tau*u)));
	for(const t of [0,.18,1]) ring(cloth,t===.18?0x959990:ink,.003,32,a=>gaiter(a,t));
}

function belts(k){
	const {chest,trunk,strip,ring,seam,grid,stud,skin,brass,plate}=k;
	for(const close of [false,true])for(const id of [2,3]){
        const ease=close?.026:.034;
        chest('waist_'+id+(close?'_Light':''));
		const pouches=id===3;
		const belt=(a,t,r=0)=>trunk(a,.933+.044*t+.19*k.beltRise+.011*sin(a+.2),ease+r);
		strip(skin,pouches?welt:ink,40,3,belt);
		for(const v of [0,1])ring(skin,welt,.0035,36,a=>belt(a,v));
		const buckle=(u,v)=>belt((u-.5)*.322,v*1.22-.11,.006);
		const hardware=pouches?brass:plate, color=pouches?gold:steel;
		for(const t of [0,1]){
			seam(hardware,color,.0048,4,v=>buckle(t,v));
			seam(hardware,color,.0048,5,u=>buckle(u,t));
		}
		seam(hardware,color,.0038,4,u=>buckle(.48+.57*u,.5));
		if(!pouches){
			for(let i=2;i<26;i++)stud(belt(tau*i/27,.5,.002),.0075,plate,steel);
			continue;
		}
		for(const side of sides){
			for(const a of [.93,2.48]){
				const pocket=(u,v,r=0)=>{
					const h=.859+v*.128+.011*side;
					return trunk(side*(a+.551*(u-.5)),h,ease+.002+.03*max(0,sin(PI*u)*sin(PI*v))**.24+r);
				};
				grid(skin,0x70432d,9,6,pocket);
				const flap=(u,v)=>pocket(.021+.958*u,.515+.485*v+.085*abs(2*u-1),.007);
				grid(skin,0x946144,8,3,flap);
				seam(skin,welt,.0031,9,u=>flap(u,0));
				stud(flap(.5,.24),.009,brass,gold);
			}
		}
	}
}

// Overlap articulated arm plates while leaving the inside of the elbow open.
function guards(k){
	const {grid,strip,section,seam,ring,stud,brass,plate,skin}=k;
	for(const side of sides){
		const {upper,lower,at}=k.arm(side);
		const wrap=(a,t,r=0)=>at(side*a,1.22+.65*t,.023+r);
		section('arms_2',lower.id);
		strip(skin,welt,16,4,wrap);
		for(let i=0;i<5;i++){
			const band=(a,v)=>wrap(a,(i+.21*sin(a+i*1.9)+1.15*v)/5,.003+.002*sin(PI*v));
			strip(skin,i%2?hide:0x865034,16,2,band);
			ring(skin,0xb88863,.00185,16,a=>band(a,.13));
		}
		if(side===1){
			section('arms_3',lower.id);
			strip(skin,ink,18,4,(a,t)=>wrap(a,.478+.63*t,.003));
			for(const t of [.48,1.096])ring(plate,gunmetal,.0055,18,a=>wrap(a,t,.005));
			const bezel=(a,r=1,h=0)=>wrap(PI/2+.556*sin(a)*r,.792+.223*cos(a)*r,.011+h);
			grid(plate,gunmetal,20,2,(u,v)=>bezel(tau*u,.002+.998*v),true);
			ring(plate,steel,.0046,20,bezel);
			section('arms_3_Glow',lower.id);
			seam(plate,0x53e7da,.0029,16,t=>bezel(.7+4.93*t,.67,.003));
			seam(plate,0x53e7da,.002,2,t=>bezel(1.2,.71*t,.004));
		}
		for(const id of [2,3]){
			const gladiator=id===2;
			if(gladiator&&side>0)continue;
			section('shoulders_'+id,upper.id);
			for(let layer=gladiator?2:1;layer>=0;layer--){
				const shell=(u,v,r=0)=>{
					const a=side*(PI/2+(u-.5)*(gladiator?3.91:3.29));
					const width=(.117-.006*layer)*upper.scale;
					const along=layer===0?-.27*cos(1.95*v)+.118*v:.118*layer+.154*v+.018;
					const dome=layer===0?.101+.91*sin(1.83*v):.956;
					const radius=width*dome+r+.007*sin(PI*v)+.009*(gladiator?cos(7*PI*u)*sin(PI*v):0);
					return upper.surface(a,along-.069*(u-.5)**2,radius,radius+.008,side*.007,-.01,.826);
				};
				grid(gladiator?brass:plate,gladiator?(layer?0x83603d:0xc69352):layer?gunmetal:charcoal,16,6,shell);
				seam(plate,gladiator?edge:steel,.0051,16,t=>shell(t,1,.002));
				for(const s of [.13,.87])stud(shell(s,.81,.002),.007,plate,gladiator?gunmetal:steel);
				if(!gladiator){
					section('shoulders_3_Glow',upper.id);
					seam(plate,0x70e8e9,.0037,10,t=>shell(.17+t*.66,.721,.004));
					section('shoulders_3',upper.id);
				}
			}
		}
	}
}

export function equipment(k){
	eyewear(k);
	necklaces(k);
	belts(k);
	guards(k);
	weapons(k);
	shields(k);
}
