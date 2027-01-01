import { execFileSync } from 'node:child_process';
import { createServer } from 'node:http';
import { once } from 'node:events';
import { mkdir,readFile,writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import {Miniflare,convertV4MiniflareOptions} from 'miniflare';
export const root=path.dirname(fileURLToPath(import.meta.url));
// Never the same port twice in one run: a released port can be handed out again.
const handedOut=new Set();
export async function freePort(){for(;;){const server=createServer();server.listen(0,'127.0.0.1');await once(server,'listening');const port=server.address().port;await new Promise(resolve=>server.close(resolve));if(!handedOut.has(port)){handedOut.add(port);return port;}}}
const {compatibility_date:compatibilityDate,compatibility_flags:compatibilityFlags}=JSON.parse(await readFile(path.join(root,'wrangler.jsonc'),'utf8'));
// The built Worker with the settings of wrangler.jsonc.
export const worker=(name,bindings,coordinator={})=>({
  name,bindings,compatibilityDate,compatibilityFlags,modulesRoot:path.join(root,'build'),
  modules:[{type:'ESModule',path:path.join(root,'build/index.js')},{type:'CompiledWasm',path:path.join(root,'build/index_bg.wasm')}],
  durableObjects:{DELIVERY:{className:'DeliveryCoordinator',useSQLite:true,...coordinator}},
});
export async function startWorkers(options){
  const mf=new Miniflare(convertV4MiniflareOptions({cf:false,host:'127.0.0.1',port:await freePort(),...options}));
  try{await mf.ready;}catch(error){await mf.dispose();throw error;}
  return mf;
}
// A review starts many runtimes at once, and builds before the first.
let built=process.env.GATEWAY_WORKER_BUILT==='yes';
function build(){
  if(built)return;
  execFileSync('worker-build',['--dev'],{cwd:root,stdio:['ignore','ignore','inherit'],env:{PATH:process.env.PATH,HOME:process.env.HOME,RUSTUP_TOOLCHAIN:process.env.RUSTUP_TOOLCHAIN||'stable'}});
  built=true;
}
// Clients reach workerd's own socket. `wrangler dev` puts a proxy before it that
// keeps connections, and answers 500 when it takes one that was idle for the
// five seconds after which workerd closes it.
export async function startRuntime({apiOrigin,uiOrigin=apiOrigin,mode='all',auth='anonymous',port=0,artifact='query-workerd.log',requestBytes=16*1024*1024,live={}}={}){
  build();port ||= await freePort();const publicOrigin=`http://127.0.0.1:${port}`;let log='';
  const bindings={PUBLIC_ORIGIN:publicOrigin,UI_ORIGIN:uiOrigin,API_ORIGIN:apiOrigin,DELIVERY_MODE:mode,AUTH:auth,REQUEST_BYTES:String(requestBytes),LIVE_LIMITS:JSON.stringify(live)};
  const save=async()=>{await mkdir(path.join(root,'artifacts'),{recursive:true});await writeFile(path.join(root,'artifacts',artifact),log);};
  let mf;
  try{mf=await startWorkers({
    handleStructuredLogs:({level,message})=>{log+=`${level}: ${message}\n`;},
    workers:[{...worker('gateway',bindings),unsafeDirectSockets:[{host:'127.0.0.1',port,proxy:false}]}],
  });}catch(error){log+=`${error.stack}\n`;await save();throw error;}
  const stop=async()=>{await mf.dispose();await save();};
  return {publicOrigin,port,stop,logs:()=>log};
}
