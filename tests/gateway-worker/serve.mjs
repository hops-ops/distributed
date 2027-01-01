// The gateway before an origin, for a test in another process: it says where it
// listens, and stops when that process ends or closes this one's input.
import {startRuntime} from './runtime.mjs';
const runtime=await startRuntime({apiOrigin:process.env.GATEWAY_ORIGIN,mode:'live',auth:'bearer',artifact:`review-${process.pid}.log`,live:JSON.parse(process.env.LIVE_LIMITS)});
console.log(runtime.publicOrigin);
process.stdin.resume();
process.stdin.on('end',async()=>{await runtime.stop();process.exit();});
