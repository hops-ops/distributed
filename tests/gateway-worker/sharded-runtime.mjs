import {freePort,startWorkers,worker} from './runtime.mjs';
export async function startShardedRuntime(apiOrigin){
  const port=await freePort();const publicOrigin=`http://127.0.0.1:${port}`;
  const bindings={PUBLIC_ORIGIN:publicOrigin,UI_ORIGIN:apiOrigin,API_ORIGIN:apiOrigin,DELIVERY_MODE:'all'};
  const ingress=name=>worker(name,{...bindings,INGRESS_ID:name},{scriptName:'coordinator'});
  const mf=await startWorkers({workers:[
    {name:'test-distributor',unsafeDirectSockets:[{host:'127.0.0.1',port,proxy:false}],modules:true,compatibilityDate:'2026-09-03',compatibilityFlags:['enable_request_signal'],serviceBindings:{A:'ingress-a',B:'ingress-b'},script:`export default {fetch(request,env){const url=new URL(request.url);const target=url.searchParams.get('__ingress')==='b'?env.B:env.A;url.searchParams.delete('__ingress');const outbound=new Request(url,request);if(request.headers.get('x-fixture-cancel')==='yes'){const controller=new AbortController();setTimeout(()=>controller.abort(),500);return target.fetch(new Request(outbound,{signal:controller.signal}));}return target.fetch(outbound);}}`},
    ingress('ingress-a'),ingress('ingress-b'),worker('coordinator',{...bindings,INGRESS_ID:'coordinator'}),
  ]});
  return {publicOrigin,stop:()=>mf.dispose(),at:(index,path)=>`${publicOrigin}${path}${path.includes('?')?'&':'?'}__ingress=${index%2?'b':'a'}`};
}
