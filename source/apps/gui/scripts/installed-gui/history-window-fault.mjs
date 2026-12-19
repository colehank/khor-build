// Faults only the first actual missing window of one owned synthetic history.
// No response fulfillment, fetch/IPC patch, clock or application callback edit.
import assert from 'node:assert/strict';
import {setTimeout as delay} from 'node:timers/promises';
import {installedPage,assertIsolatedHome} from './sampler.mjs';
import {selectVisibleReadingWord,checkInstalledReadingPath} from './reading-performance.mjs';

const kinds=new Set(['weak-network','single-read-failure','persistent-read-failure','cancel-held']);
const json=value=>{try{return JSON.parse(value);}catch{return null;}};
const same=(a,b)=>a.id===b.id&&a.binding===b.binding&&a.cursor===b.cursor&&a.newer===b.newer;
const key=value=>typeof value==='string'&&value.length>0&&value.length<131072;
const endpoint=value=>{const url=new URL(value);assert(url.protocol==='http:'&&url.hostname==='127.0.0.1'&&url.port&&!url.username&&!url.password&&!url.search&&!url.hash&&url.pathname==='/');return url.origin;};
const numeric=episode=>({observedRequests:episode.observed,failedRequests:episode.failed,delayedRequests:episode.delayed,
 minDelayMs:episode.delays.length?Math.min(...episode.delays):0,successfulResponses:episode.succeeded,cancelledRequests:episode.cancelled,
 cancelCommands:episode.cancelCommands,pendingRequests:episode.pending,latched:!!episode.window,failureCode:episode.failure});
async function bounded(work){let timer;try{return await Promise.race([Promise.resolve().then(work),new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error('history fault boundary timed out')),15_000);})]);}finally{clearTimeout(timer);}}

// Exported for controlled protocol regressions. Production callers must use
// installHistoryWindowFault, which proves native target/home/fixture first.
export class HistoryWindowFault {
 constructor(session,{origin,token,id,newer=false,cursor=null,kind,delayMs=750}){
  assert(kinds.has(kind)&&key(id)&&(!newer||key(cursor))&&(!cursor||key(cursor)));
  this.session=session;this.origin=endpoint(origin);this.token=token;this.id=id;this.newer=newer;this.cursor=cursor;this.kind=kind;this.delayMs=delayMs;
  this.episode=null;this.paused=new Map();this.network=new Map();this.failure=0;this.closed=false;
  this.handlers={
   'Fetch.requestPaused':event=>{void this.pause(event).catch(()=>{this.failure=2;void (this.paused.has(event.requestId)?this.resume(event.requestId):this.send('Fetch.continueRequest',{requestId:event.requestId})).catch(()=>{});});},
   'Network.responseReceived':event=>{const row=this.network.get(event.requestId);if(row)row.status=event.response.status;},
   'Network.loadingFinished':event=>this.finished(event.requestId,false,false),
   'Network.loadingFailed':event=>this.finished(event.requestId,true,event.canceled===true),
   'Network.requestWillBeSent':event=>this.cancelCommand(event.request),
  };
 }
 send(method,args){return bounded(()=>this.session.send(method,args));}
 auth(request,path){
  if(request.url!==this.origin+path||request.method!=='POST')return false;
  return!this.token||Object.entries(request.headers??{}).some(([name,value])=>name.toLowerCase()==='x-khor-window-token'&&value===this.token);
 }
 body(request){return typeof request.postData==='string'&&request.postData.length<=262144?json(request.postData):null;}
 async start(){
  for(const [name,handler]of Object.entries(this.handlers))this.session.on(name,handler);
  try{await this.send('Network.enable');await this.send('Fetch.enable',{patterns:[{urlPattern:this.origin+'/history_page',requestStage:'Request'}]});}
  catch(error){await this.close().catch(()=>{});throw error;}
 }
 enter(){
  assert(!this.closed&&(!this.episode||this.episode.finalized)&&this.paused.size===0,'overlapping history condition');
  this.episode={active:true,finalized:false,window:null,observed:0,failed:0,delayed:0,delays:[],succeeded:0,cancelled:0,cancelCommands:0,pending:0,faults:0,failure:0,first:true};
 }
 async pause(event){
  const request=event.request,body=this.auth(request,'/history_page')?this.body(request):null,episode=this.episode;
  if(!episode||episode.finalized||!body||body.id!==this.id||!key(body.binding)||!key(body.requestKey)||!key(body.cursor)||body.newer!==this.newer||this.cursor&&body.cursor!==this.cursor){await this.send('Fetch.continueRequest',{requestId:event.requestId});return;}
  if(!episode.window){if(!episode.active){await this.send('Fetch.continueRequest',{requestId:event.requestId});return;}episode.window={id:body.id,binding:body.binding,cursor:body.cursor,newer:body.newer};}
  if(!same(episode.window,body)){await this.send('Fetch.continueRequest',{requestId:event.requestId});return;}
  if(!event.networkId||this.network.size>=128){episode.failure=3;await this.send('Fetch.continueRequest',{requestId:event.requestId});return;}
  const row={requestId:event.requestId,networkId:event.networkId,requestKey:body.requestKey,episode,status:0,faulted:false,finished:false,started:performance.now()};
  episode.observed++;episode.pending++;this.network.set(event.networkId,row);this.paused.set(event.requestId,row);
  if(episode.active&&episode.first){
   episode.first=false;row.held=true;
   // A forgotten exercise cannot freeze the application indefinitely.
   row.timer=setTimeout(()=>{episode.failure=4;void this.resume(row.requestId).catch(()=>{this.failure=2;});},15_000);
  }else await this.apply(row);
 }
 async apply(row){
  if(!this.paused.has(row.requestId))return;
  const episode=row.episode;clearTimeout(row.timer);row.held=false;
  if(!episode.active||this.closed)return this.resume(row.requestId);
  if(this.kind==='cancel-held'){row.held=true;row.timer=setTimeout(()=>{episode.failure=4;void this.resume(row.requestId).catch(()=>{this.failure=2;});},15_000);return;}
  if(this.kind==='weak-network'){
   // A timer may fire just before its monotonic deadline. Never release
   // the request early or round the actual observed duration up.
   const deadline=performance.now()+this.delayMs;
   const release=()=>{
    if(this.paused.get(row.requestId)!==row)return;
    const now=performance.now();
    if(now<deadline){row.timer=setTimeout(release,Math.ceil(deadline-now));return;}
    episode.delayed++;episode.delays.push(now-row.started);
    void this.resume(row.requestId).catch(()=>{this.failure=2;});
   };
   row.timer=setTimeout(release,this.delayMs);return;
  }
  if(this.kind==='single-read-failure'&&episode.faults>=1)return this.resume(row.requestId);
  episode.faults++;row.faulted=true;
  this.paused.delete(row.requestId);
  await this.send('Fetch.failRequest',{requestId:row.requestId,errorReason:'ConnectionReset'});
 }
 async resume(requestId){
  const row=this.paused.get(requestId);if(!row)return;
  clearTimeout(row.timer);row.held=false;this.paused.delete(requestId);
  if(!row.finished)await this.send('Fetch.continueRequest',{requestId});
 }
 releaseFault(){const row=[...this.paused.values()].find(row=>row.held);assert(row,'no actual missing request is held');return this.apply(row);}
 finished(id,failed,cancelled){
  const row=this.network.get(id);if(!row)return;
  row.finished=true;const episode=row.episode;episode.pending--;clearTimeout(row.timer);this.paused.delete(row.requestId);this.network.delete(id);
  if(failed&&row.faulted)episode.failed++;
  if(cancelled)episode.cancelled++;
  if(!failed&&row.status===200)episode.succeeded++;
 }
 cancelCommand(request){
  const episode=this.episode;if(!episode?.window||!this.auth(request,'/history_cancel'))return;
  const body=this.body(request);if(!body||body.id!==this.id||body.binding!==episode.window.binding)return;
  if([...this.network.values()].some(row=>row.episode===episode&&row.requestKey===body.requestKey))episode.cancelCommands++;
 }
 get held(){return[...this.paused.values()].some(row=>row.held);}
 async waitFor(predicate,timeout=20_000){
  const deadline=performance.now()+timeout;
  while(!predicate()){assert(!this.failure&&!this.episode?.failure,'history gate failed');assert(performance.now()<deadline,'real history condition timed out');await delay(25);}
 }
 waitForHeld(){return this.waitFor(()=>this.held,8000);}
 waitForFailures(count){return this.waitFor(()=>(this.episode?.failed??0)>=count);}
 waitForRecovery(){return this.waitFor(()=>(this.episode?.succeeded??0)>0&&this.episode.pending===0);}
 snapshot(){return this.episode?{...numeric(this.episode),failureCode:this.failure||this.episode.failure}:null;}
 async leave(){if(this.episode)this.episode.active=false;await Promise.all([...this.paused.keys()].map(id=>this.resume(id)));}
 applied(){
  const episode=this.episode;assert(episode&&!this.failure&&!episode.failure&&episode.window,'no verified missing window condition');
  assert(episode.pending===0,'targeted history request has not settled');
  if(this.kind==='single-read-failure')assert.equal(episode.failed,1,'single failure was not observed exactly once');
  if(this.kind==='persistent-read-failure')assert(episode.failed>=3,'three actual network failures were not observed');
  if(this.kind==='weak-network')assert(episode.delayed>0&&Math.min(...episode.delays)>=this.delayMs,'real request latency was not observed');
  if(this.kind==='cancel-held')assert(episode.cancelCommands>0||episode.cancelled>0,'old history lease was not cancelled');
  else assert(episode.succeeded>0,'no genuine history response recovered');
  episode.finalized=true;
  return{...numeric(episode),layer:'link-throttle',gateCode:1};
 }
 async close(){
  if(this.closed)return;this.closed=true;
  let error;
  try{await this.leave();}catch(failure){this.failure=2;error=failure;}
  try{await this.send('Fetch.disable');}catch(failure){this.failure=2;error??=failure;}
  for(const [name,handler]of Object.entries(this.handlers))this.session.off(name,handler);
  if(error)throw error;
 }
}

export async function installHistoryWindowFault(page,{build,manifest,verifyNativeTarget,kind,delayMs=750,newer=false,cursor=null}){
 assert(verifyNativeTarget&&manifest?.legacyPrepared&&manifest.homeId&&kinds.has(kind));
 const source=manifest.sources.find(source=>source.shape==='long'&&source.provider==='codex'&&source.role==='legacy');
 assert(source?.legacyId&&source.decodedBytes>16*1024*1024,'use the owned prepared long fixture');
 await installedPage(page,build);await assertIsolatedHome(page,manifest.homeId);await verifyNativeTarget(page);
 const transport=await page.evaluate(()=>window.__KHOR_WINDOW_TRANSPORT__?{...window.__KHOR_WINDOW_TRANSPORT__}:null);
 if(!transport)return{supported:false,reasonCode:1}; // Native invoke is not HTTP.
 assert(typeof transport.token==='string'&&transport.token.length>0&&delayMs>=250&&delayMs<=5000);
 endpoint(transport.url);
 let session;
 try{session=await page.context().newCDPSession(page);}catch{return{supported:false,reasonCode:2};}
 const gate=new HistoryWindowFault(session,{origin:transport.url,token:transport.token,id:source.legacyId,newer,cursor,kind,delayMs});
 try{await gate.start();await verifyNativeTarget(page);}catch(error){await gate.close().catch(()=>{});await session.detach().catch(()=>{});throw error;}
 return{supported:true,gate,source,close:async()=>{try{await gate.close();await verifyNativeTarget(page);}finally{await session.detach();}}};
}

export async function missingOlderExercise(page,{gate,checkpoint,requireSelection=true}){
 const view=page.locator('[data-chat-scroll]:visible').first();await view.hover();
 for(let attempt=0;attempt<40&&!gate.held;attempt++){await page.mouse.wheel(0,-240);await delay(100);}
 await gate.waitForHeld();
 await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
 if(requireSelection)await selectVisibleReadingWord(page);
 await checkpoint(); // User movement precedes the fixed pending-read anchor.
 await gate.releaseFault();
 if(gate.kind==='single-read-failure')await gate.waitForFailures(1);
 if(gate.kind==='persistent-read-failure')await gate.waitForFailures(3);
 if(gate.kind==='weak-network')await gate.waitForRecovery();
 await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
}

// Concrete adapter to the existing 30-round, original numeric/anchor/selection
// gates. Opening/settling use the owning runner's real UI and fixture only.
export async function checkInstalledMissingOlder(page,{build,manifest,verifyNativeTarget,out,kind,open,settle,diagnostics,delayMs=750}){
 assert(['weak-network','single-read-failure','persistent-read-failure'].includes(kind));
 const installed=await installHistoryWindowFault(page,{build,manifest,verifyNativeTarget,kind,delayMs});
 if(!installed.supported)return{status:'blocked',reasonCode:installed.reasonCode};
 const {gate}=installed;
 let failure;
 try{return await checkInstalledReadingPath(page,{build,out,isolatedHomeId:manifest.homeId,name:'h2-'+kind,kind,repetitions:30,requireSelection:true,automaticRecovery:true,diagnostics,
  open,settle:async(page,context)=>{if(context.phase==='after-exercise')await gate.waitForRecovery();await settle(page,context);},
  condition:{enter:()=>gate.enter(),leave:()=>gate.leave(),applied:()=>gate.applied()},
  exercise:async(page,context)=>missingOlderExercise(page,{gate,checkpoint:context.checkpoint}),
 });}catch(error){failure=error;throw error;}finally{try{await installed.close();}catch(error){if(!failure)throw error;}}
}

export async function checkInstalledMissingCancellation(page,{build,manifest,verifyNativeTarget,out,open,depart,settle,verifyDestination,diagnostics}){
 assert(open&&depart&&settle&&verifyDestination,'supply real source and destination UI hooks');
 const installed=await installHistoryWindowFault(page,{build,manifest,verifyNativeTarget,kind:'cancel-held'});
 if(!installed.supported)return{status:'blocked',reasonCode:installed.reasonCode};
 const {gate}=installed;let failure;
 try{return await checkInstalledReadingPath(page,{build,out,isolatedHomeId:manifest.homeId,name:'h2-switch-cancellation',kind:'switch-cancellation',repetitions:30,
  requireSelection:true,automaticRecovery:true,anchorPolicy:'movement',bodyPolicy:'replace',selectionPolicy:'clear',diagnostics,open,
  settle:async(page,context)=>{if(context.phase==='after-exercise')await gate.waitFor(()=>gate.episode.pending===0);await settle(page,context);},
  condition:{enter:()=>gate.enter(),leave:()=>gate.leave(),applied:()=>gate.applied()},
  exercise:async(page,context)=>{
   await missingOlderExercise(page,{gate,checkpoint:context.checkpoint});
   await depart(page,context);await verifyDestination(page,context);
   await gate.waitFor(()=>gate.episode.cancelCommands>0||gate.episode.cancelled>0);
   // Release only after the real old lease was cancelled; the genuine late
   // backend result must not replace the destination's loaded conversation.
   await gate.leave();await gate.waitFor(()=>gate.episode.pending===0);
   await settle(page,{...context,phase:'old-read-settled'});await verifyDestination(page,context);
  },verify:verifyDestination,
 });}catch(error){failure=error;throw error;}finally{try{await installed.close();}catch(error){if(!failure)throw error;}}
}
