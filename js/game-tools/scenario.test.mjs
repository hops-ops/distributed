import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { registry, runScenario } from './runner.mjs';

const surface = {name:'mobpit', schemaVersion:3, protocolVersion:1};
const scenario = {version:1,id:'walk',fixture:'local',driver:'test',surface,
	roles:['pilot','rider'],steps:['go'],timeoutMs:1000,
	checks:[{id:'arrived',required:true},{id:'photo',required:false}]};
const driver = {id:'test',fixtures:['local'],roles:['pilot','rider'],surface,
	actions:['go'],checks:['arrived','photo'],run:async ({step}) => {step('go');return {checks:{}};}};

test('unit · reject incompatible metadata before play', async () => {
	let calls=0;
	for (const change of [{version:2},{surface:{...surface,schemaVersion:9}},{roles:['pilot']},
		{steps:['exec']},{fixture:'remote'},{timeoutMs:-1},{checks:[]},{url:'https://invalid.test'}]) {
		await assert.rejects(runScenario({scenario:{...scenario,...change},driver:{...driver,run(){calls++;}}}));
	}
	assert.equal(calls,0);
});

test('contract · required checks fail closed, optional capture stays visible', async () => {
	const entry = registry([{scenario,driver}]).get('walk');
	assert.equal((await runScenario(entry)).ok,false);
	for (const [value, status, evidence] of [
		[true, 'passed', {observation:true}],
		[false, 'failed', {observation:false}],
		['skipped', 'skipped', {reason:'skipped-by-driver'}],
		[undefined, 'unavailable', {reason:'missing-observation'}],
		[{private:'omit'}, 'unavailable', {reason:'invalid-observation'}]
	]) {
		const report=await runScenario({scenario,driver:{...driver,run({step}){
			step('go');return {checks:{arrived:value,photo:'skipped'},private:'omit'};
		}}});
		assert.equal(report.ok,value === true);
		assert.deepEqual(report.checks, [
			{id:'arrived', required:true, status, ...evidence},
			{id:'photo', required:false, status:'skipped', reason:'skipped-by-driver'}
		]);
		assert.doesNotMatch(JSON.stringify(report),/omit/);
	}
	await assert.rejects(runScenario({scenario, driver:{...driver,run(){return {checks:{arrived:true}};}}}),/unfinished/);
});

test('journey · new save directory on each start and cleanup on failure', async () => {
	const roots=[];
	const play=bad=>runScenario({scenario,driver:{...driver,async run({root,step}){
		roots.push(root);
		step('go');
		const save=join(root,'save');
		await writeFile(save,'local',{flag:'wx'});
		if (bad) throw new Error('sensitive error');
		return {checks:{arrived:true}};
	}}});
	assert.deepEqual(await play(false),await play(false));
	await assert.rejects(play(true),{message:'driver-failed'});
	assert.equal(new Set(roots).size,3);
	assert.ok(roots.every(root=>!existsSync(root)));
});
