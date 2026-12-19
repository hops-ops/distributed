// Sharing is invisible: a request the Worker gateway cannot share runs alone
// and gets exactly what it gets with delivery off.
import assert from 'node:assert/strict';
import {startRuntime} from './runtime.mjs';
const apiOrigin=process.env.GATEWAY_ORIGIN;
assert.ok(apiOrigin?.startsWith('http://127.0.0.1:'),'isolated origin required');
const context=JSON.parse(process.env.FRESHNESS_CONTEXT);
const query='query WorkerAlone { causal_query_views { title } }';
const stale=Object.entries({schemaHash:'stale-schema',authorizationGeneration:'stale-generation',cacheScope:'another-subject'})
  .map(([field,value])=>({field,body:JSON.stringify({query,extensions:{gatewayFreshness:{...context,[field]:value}}})}));
const post=async(runtime,body)=>{const response=await fetch(runtime.publicOrigin+'/graphql',{method:'POST',headers:{'content-type':'application/json'},body});return {status:response.status,body:await response.text()};};
const control=async(path,body)=>{assert.ok((await fetch(apiOrigin+path,{method:'POST',body})).ok);};
async function until(predicate){for(let n=0;n<300;n++){if(await predicate())return;await new Promise(resolve=>setTimeout(resolve,20));}throw Error('coordinator condition not reached');}
await control('/__release');
let runtime=await startRuntime({apiOrigin,mode:'none',artifact:'fallback-none-workerd.log'});
const expected=new Map();
try{
  for(const {field,body} of stale){
    const answer=await post(runtime,body);
    assert.equal(answer.status,200,answer.body);
    assert.equal(JSON.parse(answer.body).errors?.[0]?.extensions?.code,'FRESHNESS_SCOPE_CHANGED',answer.body);
    expected.set(field,answer);
  }
}finally{await runtime.stop();}
for(const mode of ['flights','all']){
  runtime=await startRuntime({apiOrigin,mode,artifact:`fallback-${mode}-workerd.log`});
  try{
    for(const checks of [true,false]){
      await control('/__lenient',String(!checks));
      for(const {field,body} of stale)assert.deepEqual(await post(runtime,body),expected.get(field),`stale ${field}, ${mode}, origin checks context: ${checks}`);
    }
    await control('/__lenient','false');
    console.log(`PASS ${mode}: a stale freshness context runs alone and matches delivery off`);
  }finally{await runtime.stop();}
}
// A full registry: 128 admitted consumers fill the fixture's only group, so
// the next identical read cannot join and must run alone, not fail.
runtime=await startRuntime({apiOrigin,mode:'flights',artifact:'fallback-full-workerd.log'});
try{
  const body=JSON.stringify({query});
  const consumers=async()=>(await(await fetch(runtime.publicOrigin+'/__coordinators')).json()).reduce((n,c)=>n+c.query[2],0);
  await control('/__block');
  const held=Promise.all(Array.from({length:128},()=>post(runtime,body)));held.catch(()=>{});
  await until(async()=>await consumers()===128);
  const alone=await post(runtime,body);
  assert.equal(alone.status,200,alone.body);
  assert.equal(JSON.parse(alone.body).data.causal_query_views[0].title,'causal row',alone.body);
  assert.equal(await consumers(),128);
  await control('/__release');
  for(const answer of await held)assert.deepEqual(JSON.parse(answer.body).data,JSON.parse(alone.body).data);
  console.log('PASS full registry: a consumer that cannot join runs alone');
}finally{await runtime.stop();}
