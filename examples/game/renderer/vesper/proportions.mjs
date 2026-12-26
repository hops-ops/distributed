// Fit the neutral profile once, before export. The same smooth transform
// acts on the skin and on every material panel, including its seams.
// Derivatives transport the original normals across split body regions.
import * as T from 'three';
import { V, smooth, bell } from '/patterns.mjs';

function baseTop(ctx) {
	const mesh=ctx.group.getObjectByName('Sports_top');
	const g=ctx.group.getObjectByName('shirt_2_Knit').geometry.clone();
	const {position:p,color}=g.attributes;
	const slate=new T.Color(0x2c3742),edge=new T.Color(0x708287);
	for(let i=0;i<p.count;i++){
		const x=p.getX(i),y=p.getY(i),z=p.getZ(i);
		const seam=Math.abs(x)>.142&&Math.abs(z)<.046&&y<1.39;
		const tint=seam?edge:slate;
		const amount=color.getX(i);
		color.setXYZ(i,tint.r*amount,tint.g*amount,tint.b*amount);
	}
	mesh.geometry=g;
}

function restShape(p,male,looseTop,out) {
	let {x,y,z}=p;
	const v=y*(male?1.7/1.82:1);
	out.copy(p);
	if(v<.41||v>1.49||Math.abs(x)>.31)return out;
	const side=1-smooth((Math.abs(x)-.232)/.076);
	const pelvis=smooth((v-.51)/.275)*(1-smooth((v-.95)/.205))*side;
	const seat=smooth((v-.565)/.254)*(1-smooth((v-.966)/.153))*side;
	const rear=smooth((.02-z)/.157);
	const belly=smooth((v-.682)/.217)*(1-smooth((v-1.046)/.203))*side;
	const arm=1-smooth((Math.abs(x)-.144)/.082);
	const chest=bell((v-1.232)/.091)*arm;
	const front=smooth((z-.027)/.14);
	out.x*=1-pelvis*(male?.115:.132);
	out.z+=seat*rear*(male?.034:.045);
	out.z-=front*(belly*(male?.023:.014)+chest*(male?.031:.018));
	// The original loose tee has extra allowance above the back pockets.
	// Taper it through the small of the back, leaving room for the fabric.
	const hem=bell((v-.997)/.108)*side;
	out.z+=hem*smooth((-.097-z)/.083)*.026;
    if (looseTop) {
        // Take in the extra ease of the studio tee where it meets a belt.
        // Preserve the gap above the jeans and the ease around the ribs.
        const tuck=bell((v-.951)/.103)*side;
        out.x*=1-.056*tuck;
        out.z+=tuck*(.014*smooth((.025-z)/.109)-.006*smooth((z-.056)/.121));
    }
	return out;
}

export function fitRest(ctx,name) {
	const male=name==='Kael';
	if(male)baseTop(ctx);
	const p=V(),base=V(),n=V(),t=V(),jac=new T.Matrix3(),normalMatrix=new T.Matrix3();
	let looseTop;
const derivative=(offset)=>restShape(p.clone().addScaledVector(offset,.0003),male,looseTop,V()).sub(base).multiplyScalar(1/.0003);
	const axes=[V(1,0,0),V(0,1,0),V(0,0,1)];
	for(const mesh of ctx.group.children){
		if(!mesh.isSkinnedMesh||!mesh.visible)continue;
		if(!/^(Body_|Underlayer_|Sports_|Boxers|Crew |Trousers|Ankle_|Tucked_|Jeans |Training_|Tunic_|Belt_|Liner_|VestSleeve_|Thermal_|Pauldron_|Harness_|shirt_|coat_|legs_|waist_|shoulders_|neck_)/.test(mesh.name))continue;
		looseTop=/^(Crew |Sports_|Thermal_|shirt_)/.test(mesh.name);
const {position,normal,tangent}=mesh.geometry.attributes;
		for(let i=0;i<position.count;i++){
			p.fromBufferAttribute(position,i);
			restShape(p,male,looseTop,base);
			if(base.distanceToSquared(p)<1e-15)continue;
			const [a,b,c]=axes.map(derivative);
			jac.set(a.x,b.x,c.x,a.y,b.y,c.y,a.z,b.z,c.z);
			normalMatrix.copy(jac).invert().transpose();
			n.fromBufferAttribute(normal,i).applyMatrix3(normalMatrix).normalize();
			normal.setXYZ(i,n.x,n.y,n.z);
			if(tangent){
				t.fromBufferAttribute(tangent,i).applyMatrix3(jac).normalize();
				tangent.setXYZ(i,t.x,t.y,t.z);
			}
			position.setXYZ(i,base.x,base.y,base.z);
		}
	}
}
