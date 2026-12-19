// Reused by packaged WKWebView/WebView2 entry points. No fetch interception,
// fixture seeding or browser launch here; the caller owns the isolated app.
import assert from 'node:assert/strict';
import {summarizeInstalledControl} from './metrics.mjs';
import {mkdir,writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {controlState,clickExercise,exerciseSpecialInputs} from './glisse-exercise.mjs';
import {controlFailure,controlNumericVerdict,controlNumericError} from './control-result.mjs';
import {observeRailLayout} from './rail-layout.mjs';

const safe=name=>name.replace(/[^a-z0-9_-]/gi,'-');
const frame=page=>page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
async function native(page,build){
 assert(build?.sha&&build?.version&&build?.installer,'record exact candidate SHA, version and installed artifact');
 assert(await page.evaluate(()=>!!(window.__TAURI_INTERNALS__||window.__KHOR_WINDOW_TRANSPORT__)),'use the installed native app');
 assert(await page.evaluate(()=>!!window.__khorPerformance),'candidate lacks the opt-in production sampler');
}
async function begin(page){await page.evaluate(()=>window.__khorPerformance.start());await delay(10_000);}
async function collect(page,events){
 const value=await page.evaluate(()=>window.__khorPerformance.snapshot());
 for(const sample of value.samples)events.set(sample.request+':'+sample.stage+':'+sample.at,sample);
 return value;
}
async function finish(page,events,out,name,build,checks){
 const value=await page.evaluate(()=>window.__khorPerformance.stop());
 for(const sample of value.samples)events.set(sample.request+':'+sample.stage+':'+sample.at,sample);
 const trace={...value,samples:[...events.values()].sort((a,b)=>a.at-b.at)};
 await mkdir(out,{recursive:true});await writeFile(join(out,safe(name)+'.json'),JSON.stringify({build,checks,...trace},null,2));
 return trace;
}
const selected=control=>control.locator('button.lg-tab,a.lg-tab,[role=tab]').filter({visible:true}).evaluateAll(nodes=>nodes.findIndex(node=>node.hasAttribute('data-selected')||node.getAttribute('aria-selected')==='true'));
const buttons=control=>control.locator('button.lg-tab,a.lg-tab,[role=tab]').filter({visible:true});

/** Actual clicks and cancelled drags on a stable production control. Call once
 * per wide/narrow main navigation and each reachable segmented entry point.
 * prepare is allowed to navigate via the real UI, never to replace the control. */
export async function checkInstalledControl(page,{out,build,name,selector,prepare,repetitions=30,guard,kind=selector.includes('[data-segmented]')?'segmented':'main'}){
 const events=new Map(),checks={clicks:0,rapidClicks:0,cancelledDrags:0,guard:false,keyboardArrow:false,keyboardHome:false};
 let stageCode=1,iteration=-1,started=false,primary,captureFailure,metrics,numeric;
 try{
  await native(page,build);assert(repetitions>=30);await prepare?.(page);
  const control=page.locator(selector).filter({visible:true}).first();await control.waitFor();
  const shape=await controlState(page,selector),indices=shape.entries.filter(entry=>!entry.disabled&&(kind!=='main'||entry.landing&&!entry.more)).map(entry=>entry.index);
  assert(indices.length>=2,'control needs two enabled real destinations');
  const exercise=clickExercise({selector,indices,application:true,kind});
  stageCode=2;await begin(page);started=true;
  stageCode=3;
  for(iteration=0;iteration<repetitions;iteration++){
   await exercise(page);checks.clicks++;await delay(1200);
   if(iteration%10===9)await collect(page,events);
  }
  iteration=-1;
  const special=await exerciseSpecialInputs(page,{selector,indices,application:true,kind,onPhase:phase=>{
   stageCode=phase==='rapid'?4:phase==='drag'?5:9;
   if(phase==='drag')checks.rapidClicks=8;
   if(phase==='keyboard')checks.cancelledDrags=1;
  }});
  checks.rapidClicks=special.rapidClicks;checks.cancelledDrags=special.cancelledDifferentTargetDrags;checks.keyboardArrow=special.keyboardArrow;checks.keyboardHome=special.keyboardHome;
  await collect(page,events);
  if(guard){stageCode=6;await guard(page,{control,buttons:buttons(control),selected:()=>selected(control)});checks.guard=true;}
 }catch(error){primary={error,failure:controlFailure(error,stageCode,iteration)};}
 finally{
  if(started){try{const trace=await finish(page,events,out,name,build,checks);metrics=summarizeInstalledControl(trace);}catch(error){captureFailure={error,failure:controlFailure(error,7,iteration)};}}
  numeric=controlNumericVerdict(metrics,repetitions);
  const numericError=!numeric.passed?controlNumericError():null;
  const failure=primary?.failure??captureFailure?.failure??(numericError?controlFailure(numericError,8):null);
  await mkdir(out,{recursive:true});
  await writeFile(join(out,safe(name)+'-metrics.json'),JSON.stringify({build,checks,metrics:metrics??null,numeric,failure,secondaryFailures:primary&&captureFailure?[captureFailure.failure]:[]},null,2));
  if(!primary&&!captureFailure&&numericError)primary={error:numericError,failure};
 }
 const failed=primary??captureFailure;
 if(failed){const error=failed.error instanceof Error?failed.error:new Error('installed control interaction failed');error.controlFailure=failed.failure;error.numeric=numeric;throw error;}
 return checks;
}

// Both ordinary items and lazily materialized large records have a source
// entry on their virtual row. Only ordinary messages have a data-history-key.
// Never fall back to an array index or a different row on a missing anchor.
export function readingAnchor(view, entry) {
 const bounds=view.getBoundingClientRect();
 const room=parseFloat(view.closest('[data-session-screen],[data-chat-surface]')?.style.getPropertyValue('--chat-composer-room'))||0;
 const rows=view.querySelectorAll('[data-history-row][data-history-entry]');
 for(const row of rows){
  if(!row.dataset.historyEntry||row.hasAttribute('data-history-space'))continue;
  if(entry!==undefined&&row.dataset.historyEntry!==entry)continue;
  const rect=row.getBoundingClientRect();
  if(rect.height<1||rect.top>=bounds.bottom-room-30||rect.bottom<=bounds.top+30)continue;
  return {entry:row.dataset.historyEntry,top:rect.top-bounds.top};
 }
 return null;
}

async function railBaseline(page,viewport,layout){
 const rail=page.locator('[data-chat-turn-index]:visible');
 await rail.locator('[data-turn-index-entry][aria-current=location]').waitFor();
 const anchor=await layout.wait();
 try{
 assert(anchor,'fixture needs a visible measured source row');
 await rail.evaluate(node=>{
  const current=node.querySelector('[aria-current=location]')?.dataset.turnIndexEntry;
  if(!current||node.querySelectorAll('[data-turn-index-entry]').length<2||node.querySelector('[aria-busy=true]'))throw Error('rail has not settled');
  const target={rail:node,current,changes:0};
  const ticks=node=>node.nodeType===1&&(node.matches?.('[data-turn-index-entry]')||node.querySelector?.('[data-turn-index-entry]'));
  const observer=new MutationObserver(records=>{for(const record of records)if([...record.addedNodes,...record.removedNodes].some(ticks))target.changes++;});
  observer.observe(node,{childList:true,subtree:true});
  window.__khorInstalledRailCheck={target,observer};
 });
 return{anchor,layout};
 }catch(error){await layout.finish().catch(()=>{});throw error;}
}
async function stableRail(page,viewport,anchor){
 const row=await viewport.evaluate(readingAnchor,anchor.entry);
 return page.locator('[data-chat-turn-index]:visible').evaluate((rail,anchorDelta)=>{
  const {target}=window.__khorInstalledRailCheck;
  return {anchorPresent:anchorDelta!==null,sameRoot:rail===target.rail,tickChanges:target.changes,sameCurrent:rail.querySelector('[aria-current=location]')?.dataset.turnIndexEntry===target.current,anchorDelta};
 },row?row.top-anchor.top:null);
}

/** An unchanged source is read through the installed App for two minutes at
 * tail and middle. Case.open must use real row/preview UI; source mutation
 * hooks may touch only the caller's disposable vendor store. */
export async function checkInstalledTurnRail(page,{out,build,name,open,idleMs=120_000,append,replace,truncate,switchAwayAndBack,journalOwned=false}){
 await native(page,build);assert(idleMs>=120_000,'release acceptance requires two minutes per reading position');
 assert(open&&append&&replace&&truncate&&switchAwayAndBack,'provide every original-source mutation and tab roundtrip hook');
 await open(page);
 const viewport=page.locator('[data-chat-scroll]:visible').first();await viewport.waitFor();
 const evidence=[];
 for(const position of ['tail','middle']){
  if(position==='tail'){
   const bottom=page.locator('[data-scroll-to-bottom]:visible').first();if(await bottom.count())await bottom.click();
  }else{
   const bar=page.locator('[data-history-scrollbar]:visible').first();
   assert(await bar.count(),'long-history acceptance needs the canonical global history scrollbar');
   const bounds=await bar.boundingBox();await page.mouse.click(bounds.x+bounds.width/2,bounds.y+bounds.height/2);
   await page.waitForFunction(()=>{const bar=document.querySelector('[data-history-scrollbar]');return bar&&!bar.hasAttribute('data-dragging')&&Number(bar.getAttribute('aria-valuenow'))>=35&&Number(bar.getAttribute('aria-valuenow'))<=65});
   await viewport.hover();await page.mouse.wheel(0,-120);
  }
  await frame(page);
  const events=new Map(),layout=await observeRailLayout(page,{out,name:safe(name),phaseCode:position==='tail'?1:2});
  let check,baseline,primary,started=false;
  try{
   // Take the fixed baseline after the EXISTING sampler warmup and genuine
   // geometry/current readiness, not before ten seconds of pending layout.
   await begin(page);started=true;await collect(page,events);
   baseline=await railBaseline(page,viewport,layout);
   await collect(page,events);
   const anchor=baseline.anchor,start=Date.now();
   while(Date.now()-start<idleMs){
    await delay(Math.min(5000,idleMs-(Date.now()-start)));await collect(page,events);
    check=await stableRail(page,viewport,anchor);
    assert(check.sameRoot,'unchanged history remounted the Turn Rail');
    assert.equal(check.tickChanges,0,'unchanged source rebuilt visible turn ticks');
    assert(check.sameCurrent,'unchanged history drifted the current turn');
    assert(check.anchorDelta!==null&&Math.abs(check.anchorDelta)<=1,'unchanged history moved or lost the measured reading anchor');
   }
  }catch(error){primary=error;}finally{
   await page.evaluate(()=>window.__khorInstalledRailCheck?.observer.disconnect());
   if(started)try{const trace=await finish(page,events,out,name+'-'+position,build,{position,...check});assert.equal(trace.samples.filter(sample=>sample.stage==='history.reset').length,0);}catch(error){primary??=error;}
   try{await layout.finish();}catch(error){primary??=error;}
   evidence.push({position,...check});
  }
  if(primary)throw primary;
 }
 // Real hover, bookmark, jump and tab roundtrip stay available after idling.
 const tick=page.locator('[data-turn-index-entry]:visible').first();await tick.hover();
 await page.locator('[data-turn-preview]:visible').waitFor();
 const save=page.locator('[data-turn-preview-save]:visible');await save.click();await tick.hover();
 await page.locator('[data-turn-preview-jump]:visible').click();await frame(page);
 await switchAwayAndBack(page);await page.locator('[data-chat-turn-index]:visible').waitFor();
 // Hooks return assertions/facts from known synthetic markers. They must
 // verify exactly-once append/no middle jump and real reset for replacement
 // and truncation; this generic runner cannot infer vendor record semantics.
 const changed={append:await append(page),replace:await replace(page),truncate:await truncate(page)};
 for(const [kind,result]of Object.entries(changed))assert(result?.passed===true||(journalOwned&&kind!=='append'&&result?.status==='not-applicable'&&result.reason),kind+' original-source acceptance is missing or failed');
 await writeFile(join(out,safe(name)+'-result.json'),JSON.stringify({build,evidence,changed,journalOwned},null,2));
 return{evidence,changed};
}
