// Fit the neutral profile once, before export. The same smooth transform
// acts on the skin and on every material panel, including its seams.
// Derivatives transport the original normals across split body regions.
import * as T from 'three';
import { V, smooth, bell } from '/patterns.mjs';

function baseTop(ctx) {
	const mesh = ctx.group.getObjectByName('Sports_top');
	const g = ctx.group.getObjectByName('shirt_2_Knit').geometry.clone();
	const { position: p, color } = g.attributes;
	const slate = new T.Color(0x2c3742),
		edge = new T.Color(0x708287);
	for (let i = 0; i < p.count; i++) {
		const x = p.getX(i),
			y = p.getY(i),
			z = p.getZ(i);
		const seam = Math.abs(x) > 0.142 && Math.abs(z) < 0.046 && y < 1.39;
		const tint = seam ? edge : slate;
		const amount = color.getX(i);
		color.setXYZ(i, tint.r * amount, tint.g * amount, tint.b * amount);
	}
	mesh.geometry = g;
}

export function restShape(p, male, looseTop, out) {
	let { x, y, z } = p;
	const v = y * (male ? 1.7 / 1.82 : 1);
	out.copy(p);
	if (v < 0.41 || v > 1.49 || Math.abs(x) > 0.31) return out;
	const side = 1 - smooth((Math.abs(x) - 0.232) / 0.076);
	const pelvis = smooth((v - 0.51) / 0.275) * (1 - smooth((v - 0.95) / 0.205)) * side;
	const seat = smooth((v - 0.565) / 0.254) * (1 - smooth((v - 0.966) / 0.153)) * side;
	const rear = smooth((0.02 - z) / 0.157);
	const belly = smooth((v - 0.682) / 0.217) * (1 - smooth((v - 1.046) / 0.203)) * side;
	const arm = 1 - smooth((Math.abs(x) - 0.144) / 0.082);
	const chest = bell((v - 1.232) / 0.091) * arm;
	const front = smooth((z - 0.027) / 0.14);
	out.x *= 1 - pelvis * (male ? 0.115 : 0.132);
	out.z += seat * rear * (male ? 0.034 : 0.045);
	// Bring the waistband back underneath the ribcage and keep the
	// sternum high. A flat chest should still have a ribcage.
	const abdomen = male ? 0.012 * bell((v - 1.06) / 0.18) : 0.019 * bell((v - 0.941) / 0.144);
	out.z -= front * (belly * (male ? 0.023 : 0.014) + abdomen * arm + chest * (male ? 0.031 : 0.018));
	if (male) out.z += front * arm * 0.006 * bell((v - 1.29) / 0.073);
	// The original loose tee has extra allowance above the back pockets.
	// Taper it through the small of the back, leaving room for the fabric.
	const hem = bell((v - 0.997) / 0.108) * side;
	out.z += hem * smooth((-0.097 - z) / 0.083) * 0.026;
	if (looseTop) {
		// Take in the extra ease of the studio tee where it meets a belt.
		// Preserve the gap above the jeans and the ease around the ribs.
		const tuck = bell((v - 0.951) / 0.103) * side;
		out.x *= 1 - 0.056 * tuck;
		out.z += tuck * (0.014 * smooth((0.025 - z) / 0.109) - 0.006 * smooth((z - 0.056) / 0.121));
	}
	return out;
}

export function fitRest(ctx, name) {
	const male = name === 'Kael';
	if (male) baseTop(ctx);
	const p = V(),
		base = V(),
		n = V(),
		t = V(),
		jac = new T.Matrix3(),
		normalMatrix = new T.Matrix3();
	let looseTop;
	const derivative = (offset) =>
		restShape(p.clone().addScaledVector(offset, 0.0003), male, looseTop, V())
			.sub(base)
			.multiplyScalar(1 / 0.0003);
	const axes = [V(1, 0, 0), V(0, 1, 0), V(0, 0, 1)];
	for (const mesh of ctx.group.children) {
		// What hangs was laid on the fitted body already.
		if (!mesh.isSkinnedMesh || !mesh.visible || mesh.userData.fitted) continue;
		if (
			!/^(Body_|Underlayer_|Sports_|Boxers|Crew |Trousers|Ankle_|Tucked_|Jeans |Training_|Tunic_|Belt_|Liner_|VestSleeve_|Thermal_|Pauldron_|Harness_|shirt_|coat_|legs_|waist_|shoulders_|neck_)/.test(
				mesh.name
			)
		)
			continue;
		looseTop = /^(Crew |Sports_|Thermal_|shirt_)/.test(mesh.name);
		const { position, normal, tangent } = mesh.geometry.attributes;
		for (let i = 0; i < position.count; i++) {
			p.fromBufferAttribute(position, i);
			restShape(p, male, looseTop, base);
			if (base.distanceToSquared(p) < 1e-15) continue;
			const [a, b, c] = axes.map(derivative);
			jac.set(a.x, b.x, c.x, a.y, b.y, c.y, a.z, b.z, c.z);
			normalMatrix.copy(jac).invert().transpose();
			n.fromBufferAttribute(normal, i).applyMatrix3(normalMatrix).normalize();
			normal.setXYZ(i, n.x, n.y, n.z);
			if (tangent) {
				t.fromBufferAttribute(tangent, i).applyMatrix3(jac).normalize();
				tangent.setXYZ(i, t.x, t.y, t.z);
			}
			position.setXYZ(i, base.x, base.y, base.z);
		}
	}
}
