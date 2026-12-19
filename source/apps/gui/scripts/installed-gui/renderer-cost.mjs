// Read-only attribution in one already verified installed WebView. No tracing,
// request interception, CSS changes, clocks or product callback substitution.
import assert from 'node:assert/strict';
import {setTimeout as delay} from 'node:timers/promises';
import {installedPage,assertIsolatedHome,startCapture,stats} from './sampler.mjs';
import {readingCheckpoint} from './reading-performance.mjs';

export const rendererFields=Object.freeze(['Timestamp','TaskDuration','ScriptDuration','LayoutDuration','RecalcStyleDuration',
 'DevToolsCommandDuration','TaskOtherDuration','V8CompileDuration','ThreadTime','ProcessTime',
 'LayoutCount','RecalcStyleCount','JSHeapUsedSize','JSHeapTotalSize','Nodes','Documents','Frames','JSEventListeners']);
const gauges=new Set(['JSHeapUsedSize','JSHeapTotalSize','Nodes','Documents','Frames','JSEventListeners']);
const resourceFields=new Set(['guiCpuSeconds','treeCpuSeconds','rssBytes','treeRssBytes','workingSetBytes','privateBytes']);
export async function rendererCostDeadline(work,ms=15_000){
 let timer;
 try{return await Promise.race([Promise.resolve().then(work),new Promise((_,reject)=>{timer=setTimeout(()=>{const error=Error('renderer diagnostic boundary timed out');error.name='RendererCostTimeout';reject(error);},ms);})]);}
 finally{clearTimeout(timer);}
}
// Unknown CDP names/values are never returned, including URL-bearing metadata.
export function selectRendererMetrics(reply){
 assert(Array.isArray(reply?.metrics),'renderer counters missing');
 const selected={};
 for(const row of reply.metrics)if(rendererFields.includes(row.name)){
  assert(!(row.name in selected)&&Number.isFinite(row.value)&&row.value>=0,'invalid renderer counter');
  selected[row.name]=row.value;
 }
 assert('Timestamp' in selected&&'TaskDuration' in selected,'required renderer counters unsupported');
 return selected;
}
export function rendererMetricDelta(before,after){
 const delta={};
 for(const name of rendererFields)if(name in before&&name in after){
  const value=after[name]-before[name];
  assert(gauges.has(name)||value>=0,'renderer counter generation changed');delta[name]=value;
 }
 return delta;
}
async function resourceSnapshot(read){
 if(!read)return null;
 const value=await read();assert(value&&Object.entries(value).every(([name,number])=>resourceFields.has(name)&&Number.isFinite(number)&&number>=0),'resource hook must return allowlisted numeric counters');
 return Object.fromEntries(Object.entries(value));
}
function minimalFrames(){
 if(window.__rc44RendererFrames)throw Error('renderer diagnostic already active');
 let id,last=0,frames=[],overflow=0;
 const tick=at=>{if(last){if(frames.length<8192)frames.push({at,duration:at-last});else overflow++;}last=at;id=requestAnimationFrame(tick);};
 id=requestAnimationFrame(tick);
 window.__rc44RendererFrames={snapshot:()=>{const result={frames,overflow};frames=[];overflow=0;last=0;return result;},stop:()=>{cancelAnimationFrame(id);delete window.__rc44RendererFrames;}};
}
const stageCodes=new Map([['frame',1],['longtask',2],['history.viewport',3],['history.project',4],['page.parse',5],['page.merge',6],['page.transport',7],
 ['sessions.read',8],['sessions.commit',9],['control.resize',10],['control.mount',11],['control.unmount',12],['lens.position',13],['reading.scroll',14],['reading.wheel',15]]);
export function summarizeRendererTrace(trace,start,end){
 const samples=(trace?.samples??[]).filter(sample=>sample.at>=start&&sample.at<=end);
 const frame=samples.filter(sample=>sample.stage==='frame').map(sample=>sample.duration),stages=new Map();
 assert(frame.every(value=>Number.isFinite(value)&&value>=0),'invalid frame duration');
 for(const sample of samples){
  const code=stageCodes.get(sample.stage)??0,row=stages.get(code)??{stageCode:code,count:0,durationMs:0,maxMs:0};row.count++;
  assert(sample.duration===undefined||Number.isFinite(sample.duration)&&sample.duration>=0,'invalid stage duration');
  if(Number.isFinite(sample.duration)){row.durationMs+=sample.duration;row.maxMs=Math.max(row.maxMs,sample.duration);}stages.set(code,row);
 }
 return{frames:stats(frame),stages:[...stages.values()].sort((a,b)=>a.stageCode-b.stageCode)};
}

/** session must belong to page; verifyNativeTarget remains the owning runner's
 * real OS/process/CDP proof. It is rechecked, never replaced with a DOM flag.
 * No raw proof, build, errors, URLs, names, paths or message data are exported.
 * exercise is optional REAL input on this same isolated view; it must honor
 * AbortSignal. Idle and exercise receive separate boundary counter deltas.
 * Output is diagnosis only, with no frame threshold/pass interpretation. */
export async function sampleRendererCost(page,{session,verifyNativeTarget,build,isolatedHomeId,seconds=5,exercise,resources,checkpoint=false,onRecord}){
 assert(session?.send&&verifyNativeTarget&&seconds>=2&&seconds<=30,'supply verified session and bounded diagnostic duration');
 assert(typeof isolatedHomeId==='string'&&isolatedHomeId.length>=16);
 const records=[];let proof,origin,ownsSampler=false;
 const report={schema:1,diagnosticOnly:true,completed:false,nativeVerified:false,records,failure:null};
 let stage=1,phaseCode=0,segmentCode=0,capture;
 const publish=()=>onRecord?.(structuredClone(report));
 const assertTarget=()=>rendererCostDeadline(async()=>{
  assert.deepEqual(await verifyNativeTarget(page),proof,'native target changed');
  assert.equal(await page.evaluate(()=>performance.timeOrigin),origin,'renderer document changed');
 });
 const metrics=async()=>{const began=performance.now(),values=selectRendererMetrics(await rendererCostDeadline(()=>session.send('Performance.getMetrics')));return{values,readMs:performance.now()-began};};
 try{
  await rendererCostDeadline(()=>installedPage(page,build));await rendererCostDeadline(()=>assertIsolatedHome(page,isolatedHomeId));
  assert(await page.evaluate(()=>!window.__khorPerformance.snapshot().enabled&&!window.__khorReadingCheckpoint&&!window.__rc44RendererFrames),'stop the owning reading capture before attribution');
  ownsSampler=true;
  stage=2;proof=await rendererCostDeadline(()=>verifyNativeTarget(page));origin=await page.evaluate(()=>performance.timeOrigin);
  await rendererCostDeadline(()=>session.send('Performance.enable'));
  // Codes: 1 off-before, 2 minimal RAF-before, 3 production observation,
  // 4 production 1Hz export, 5 export+reading checkpoint, 6 RAF-after, 7 off-after.
  for(phaseCode of [1,2,3,4,...(checkpoint?[5]:[]),6,7]){
   stage=2;await assertTarget();
   if(phaseCode===2||phaseCode===6)await page.evaluate(minimalFrames);
   if(phaseCode===3)await page.evaluate(()=>window.__khorPerformance.start());
   if(phaseCode===4||phaseCode===5)capture=await startCapture(page);
   if(phaseCode===5)await readingCheckpoint(page);
   for(segmentCode of [1,...(exercise?[2]:[])]){
    const cursor=phaseCode>=3&&phaseCode<=5?await page.evaluate(()=>window.__khorPerformance.snapshot().cursor):null;
    stage=3;const resourceBefore=await resourceSnapshot(resources),before=await metrics();
    const began=performance.now(),start=await page.evaluate(()=>performance.now());
    stage=4;
    if(segmentCode===1)await delay(seconds*1000);
    else{
     const controller=new AbortController();let timer;
     try{await Promise.race([exercise(page,{phaseCode,signal:controller.signal}),new Promise((_,reject)=>{timer=setTimeout(()=>{controller.abort();const error=Error('bounded real exercise timed out');error.name='RendererCostTimeout';reject(error);},30_000);})]);}
     finally{clearTimeout(timer);controller.abort();}
    }
    stage=5;const end=await page.evaluate(()=>performance.now()),durationMs=performance.now()-began,after=await metrics(),resourceAfter=await resourceSnapshot(resources);
    let trace,minimal;
    // collect() returns an incremental export, not the full segment. Read the
    // bounded ring from this segment's cursor to retain every measured frame.
    if(capture)await capture.collect();
    if(cursor!==null)trace=await page.evaluate(after=>window.__khorPerformance.snapshot(after),cursor);
    else if(phaseCode===2||phaseCode===6)minimal=await page.evaluate(()=>window.__rc44RendererFrames.snapshot());
    if(trace)assert.equal(trace.dropped??0,0,'observation ring overflow');
    if(minimal)assert.equal(minimal.overflow,0,'minimal frame ring overflow');
    const observed=trace?summarizeRendererTrace(trace,start,end):{frames:stats((minimal?.frames??[]).filter(row=>row.at>=start&&row.at<=end).map(row=>row.duration)),stages:[]};
    const cpuPercentOfCore={};
    for(const key of ['guiCpuSeconds','treeCpuSeconds'])if(resourceBefore?.[key]!==undefined&&resourceAfter?.[key]!==undefined){assert(resourceAfter[key]>=resourceBefore[key],'CPU generation changed');cpuPercentOfCore[key]=(resourceAfter[key]-resourceBefore[key])/(durationMs/1000)*100;}
    records.push({phaseCode,segmentCode,durationMs,rendererElapsedMs:end-start,framesObserved:!!trace||!!minimal,...observed,
     counters:{before:before.values,after:after.values,delta:rendererMetricDelta(before.values,after.values),readMs:before.readMs+after.readMs},resourceBefore,resourceAfter,cpuPercentOfCore,collections:capture?.collections??0});
    stage=6;await assertTarget();await publish();
   }
   stage=7;if(capture){await rendererCostDeadline(()=>capture.stop());capture=null;}
   await page.evaluate(()=>{window.__khorPerformance.stop();window.__rc44RendererFrames?.stop();window.__khorReadingCheckpoint?.dispose();delete window.__khorReadingCheckpoint;});
  }
  stage=8;await assertTarget();report.completed=true;report.nativeVerified=true;await publish();
 }catch(error){report.completed=false;report.failure={stageCode:stage,phaseCode,segmentCode,kindCode:error?.name==='AssertionError'?1:error?.name==='RendererCostTimeout'?3:2};try{await publish();}catch{/* Preserve the first failure. */}throw error;}
 finally{
  // Cleanup failure must not overwrite an earlier failing stage or leak text.
  try{if(capture)await rendererCostDeadline(()=>capture.stop());}catch{if(!report.failure)report.failure={stageCode:7,phaseCode,segmentCode,kindCode:2};}
  if(ownsSampler)await rendererCostDeadline(()=>page.evaluate(()=>{window.__khorPerformance?.stop();window.__rc44RendererFrames?.stop();window.__khorReadingCheckpoint?.dispose();delete window.__khorReadingCheckpoint;})).catch(()=>{});
 }
 return report;
}

// Existing loaded-read gesture, bounded and genuinely delivered through the
// connected page's input API. The runner still owns native input proof.
export async function rendererReadingExercise(page,{signal}){
 const view=page.locator('[data-chat-scroll]:visible').first();await view.hover();
 const before=await view.evaluate(el=>{if(Math.min(el.scrollTop,el.scrollHeight-el.clientHeight-el.scrollTop)<180)throw Error('insufficient loaded scroll range');return el.scrollTop;});
 for(const direction of [1,-1]){
  for(let index=0;index<3;index++){
   signal.throwIfAborted();await page.mouse.wheel(0,direction*50);await delay(100,undefined,{signal});
  }
  if(direction===1)assert((await view.evaluate(el=>el.scrollTop))-before>=100,'diagnostic input did not move loaded content');
 }
 await delay(250,undefined,{signal});
 const after=await view.evaluate(el=>el.scrollTop);
 assert(Math.abs(after-before)<=1,'diagnostic scroll did not return to its anchor');
}
