// node distributed_game_world/tests/references/weather-probe.mjs /path/to/AllWeatherJS
// Independent CPU fixtures from the MIT upstream. These probes require no
// renderer, assets, DOM or dependencies beyond Node.
import { pathToFileURL } from 'node:url';
import { resolve } from 'node:path';
const root = process.argv[2];
if (!root) throw new Error('Pass the path to a checkout of AllWeatherJS');
const from = async path => import(pathToFileURL(resolve(root, path)).href);
const { sunPosition } = await from('src/weather/solar.js');
const { solarBeam, directTint, skyRadiance, bakeDaylight } = await from('src/weather/solar-air.js');
const { bakeAtmosphere, airRadiance, airExposure } = await from('src/weather/atmosphere.js');
const { layerPath, airProfile, transmission } = await from('src/air.js');
const { createWeather, nextWeather, presets } = await from('src/weather.js');
const { strokeAt, lightning } = await from('src/weather/lightning.js');
const { createStormFront } = await from('src/storm-front.js');

const xyz = ({ x, y, z }) => [x, y, z];
const rgb = ({ r, g, b }) => [r, g, b];
const select = (object, keys) => keys.map(key => object[key]);
const optical = ['leader', 'returnStroke', 'impact', 'afterglow', 'bolt', 'charge'];
const controls = ['clouds','speed','rain','fog','snow','storm'];
const deposits = ['wetness','leafWater','fabric','snowCover'];
const air = bakeAtmosphere();
const legacyDaylight = bakeDaylight();
const fnv = bytes => bytes.reduce((hash,byte)=>BigInt.asUintN(64,(hash^BigInt(byte))*0x100000001b3n),0xcbf29ce484222325n).toString(16);
const profile = airProfile({clouds:.78, fog:.21, rain:.66, snow:.12}, 157);
const conditions = [
  [0.42, 0.38, 0.72, 0.31],
  [0.42, 0.035, -0.075, 0.9],
  [4.2, -0.32, 0.18, -0.21],
  [1.1, 0.21, 0.62, 0.67, {steps:32,distance:12.5,higher:false}],
];
const weather = createWeather({preset:'clear', hour:23.98, day:365, seed:-41, transition:3, timeScale:60, flashes:false});
const snapshot = w => ({preset:w.preset, time:w.state.time, hour:w.state.hour, day:w.state.day,
  conditions:select(w.state,controls), deposits:select(w.state,deposits), flow:xyz(w.state.flow),
  airTravel:w.state.airTravel, wind:[w.state.windX,w.state.windZ], sun:xyz(w.state.sun), moon:xyz(w.state.moon),
  light:select(w.state,['night','sunset','daylight','moonlight','sunlight','ambient']), tint:rgb(w.state.tint), horizon:rgb(w.state.horizon)});
const weatherFrames = [];
for (const [preset, steps] of [['storm',[.1,.6,2.4]], ['snow',[1.7,5.25]], ['clear',[8.2]]]) {
  weather.set(preset);
  for(const dt of steps) { weather.update(dt,{x:71,z:-53}); weatherFrames.push(snapshot(weather)); }
}
const candidates = Object.keys(presets);
const forecasts = [];
for(const season of [0,1,2,3]) for(const hour of [5.4,13.2,22.0]) {
  forecasts.push(candidates.map(preset=>Array.from({length:16},(_,i)=>candidates.indexOf(nextWeather({season,hour,day:225,weather:preset}, i-31))).join('')));
}
const auto = createWeather({preset:'clear', seed:7, hour:17.2, day:180, season:0, forecastEvery:2.5, flashes:false});
const autoFrames=[];
for(const dt of [2.5, 4.1, 8.3, 15.8]) { auto.update(dt); autoFrames.push(snapshot(auto)); }
const s = {time:0,storm:.83,flash:{id:0,time:-2,strength:0}};
const update = lightning(-41);
const readStrike = () => {
  const p=s.strike;
  if(!p)return null;
  return {id:p.id,time:p.source.time,ground:[p.source.x,p.source.z],cloud:[p.cloudX,p.source.y,p.cloudZ],strength:p.source.strength,age:p.age,optical:select(p,optical),globalCharge:s.charge};
};
const observer = {x:72,z:-59};
const events=[];
update(s,observer);
while(!s.strike && s.time<10){s.time+=.02;update(s,observer);}
const due=s.strike.source.time;
events.push(readStrike());
for(const age of [0.035,.167,.4,1.7,2.5]){
  s.time=due+age; update(s,{x:83,z:42}); events.push(readStrike());
}
while(!s.strike && s.time<40){s.time+=.04;update(s,{x:83,z:42});}
events.push(readStrike());
s.storm=0;update(s,observer);events.push(readStrike());
const front=createStormFront({seed:-7,duration:88,span:2700,direction:217,origin:{x:230,z:-148}});
const frontFrames = [0,13.8,28.2,front.events[0].time-.05,front.events[0].time+.17,front.events[1].time+.1,65.1,88.0].map(seconds=>{
  const p=front.sample(seconds,71,-53);
  return {time:seconds,values:select(p,['phase','weight','local','gust','speed','windX','windZ','band','rain','spray','storm','clouds','fog','travel','coveredTime']),stroke:p.source?{id:p.event,ground:[p.source.x,p.source.z],cloud:[p.cloudX,p.source.y,p.cloudZ],optical:select(p,optical)}:null};
});
console.log(JSON.stringify({
 solar:{positions:[[17.4,217,39,60],[4.8,20,-33,-12],[12,81,0,0]].map(p=>xyz(sunPosition(...p))),
  tints:[.043,.25,.7,-.1].map(e=>rgb(directTint({},e))),
  beam:[[.42,.04,96],[.014,-.002,64],[25,-.025,96],[1,-.12,64]].map(p=>solarBeam(...p))},
 legacySky:{radiance:[[.5,.71,.1],[.02,-.07,.8],[.19,.033,-.3],[1,.22,1]].map(p=>skyRadiance(...p)),bytes:legacyDaylight.length,fnv64:fnv(legacyDaylight),samples:[0,1320,7560,37000,87228,115196].map(i=>Array.from(legacyDaylight.slice(i,i+4)))},
 localAir:{profile,paths:[[1800,42,42,157,89],[72,10,10.0000001,4,270],[1600,-12,245,157,89],[1600,245,-12,157,89]].map(p=>layerPath(...p)),transmission:transmission(profile,900,18,82)},
 atmosphere:{radiance:conditions.map(p=>airRadiance(air,...p)), exposure:[.72,.10,-.068,-.19].map(e=>airExposure(air,e))},
 weatherFrames,forecasts,autoFrames,
 optical:[0,1].map(index=>[-.14,-.08,-.001,0,.04,.15,.308,.38,.9,2.3,2.4].map(age=>select(strokeAt(age,.83,index,{}),optical))),
 events,frontEvents:front.events,frontFrames,
},null,2));
