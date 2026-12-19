// Native page and navigation/real-source condition hooks belong to the runner.
// This module never replaces fetch, IPC, clocks, Khor data or success replies.
import assert from 'node:assert/strict';
import {mkdir,writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {installedPage,startCapture,memorySnapshot,rendererNow,safeName,anonymousStages,assertIsolatedHome,stats} from './sampler.mjs';
import {summarizeReading,validateReadingMetrics} from './reading-metrics.mjs';

export async function readingCheckpoint(page,{requireSelection=false}={}){
 return page.evaluate(({requireSelection})=>{
  const visible=selector=>[...document.querySelectorAll(selector)].find(node=>node.getClientRects().length&&node.getBoundingClientRect().height>0);
  const view=visible('[data-chat-scroll]');if(!view)throw Error('open a real history viewport before taking an anchor');
  const bounds=view.getBoundingClientRect(),room=parseFloat(view.closest('[data-session-screen],[data-chat-surface]')?.style.getPropertyValue('--chat-composer-room'))||0;
  const sourceRows=()=>[...(view.querySelector('[data-virtual-list]')?.children??[])].filter(node=>node.hasAttribute('data-history-row')&&node.dataset.historyEntry&&!node.hasAttribute('data-history-space'));
  const rows=sourceRows();
  const node=rows.find(node=>{const box=node.getBoundingClientRect();return box.height>1&&box.top<bounds.bottom-room-30&&box.bottom>bounds.top+30});if(!node)throw Error('no measured visible source row');
  const selected=document.getSelection()?.toString()??'';if(requireSelection&&!selected)throw Error('select real text with native input before the checkpoint');
  window.__khorReadingCheckpoint?.dispose();
  const state={entry:node.dataset.historyEntry,top:node.getBoundingClientRect().top-bounds.top,rowHeight:node.getBoundingClientRect().height,width:bounds.width,height:bounds.height,selected,hadSelection:!!selected,bodyClears:0,manualRetries:0};
  // Child mutations can arrive for every streamed token. Inspect only the
  // bounded virtual row children, without scanning or measuring record text.
  const inspect=()=>{if(!view.isConnected||!sourceRows().some(node=>node.childElementCount>0))state.bodyClears++;};
  const observer=new MutationObserver(inspect);observer.observe(view,{childList:true,subtree:true});
  const clicked=event=>{if(event.target.closest?.('[data-history-boundary] button'))state.manualRetries++;};document.addEventListener('click',clicked,true);
  window.__khorReadingCheckpoint={state,dispose:()=>{observer.disconnect();document.removeEventListener('click',clicked,true)}};
  return{rowHeight:state.rowHeight,viewportWidth:bounds.width,viewportHeight:bounds.height,selectionPresent:state.hadSelection};
 },{requireSelection});
}
export async function readingFacts(page){
 return page.evaluate(()=>{
  const state=window.__khorReadingCheckpoint?.state;if(!state)throw Error('missing reading checkpoint');
  const visible=selector=>[...document.querySelectorAll(selector)].find(node=>node.getClientRects().length&&node.getBoundingClientRect().height>0),view=visible('[data-chat-scroll]'),bounds=view?.getBoundingClientRect();
  const rows=[...(view?.querySelector('[data-virtual-list]')?.children??[])].filter(node=>node.hasAttribute('data-history-row')&&node.dataset.historyEntry&&!node.hasAttribute('data-history-space')&&node.getBoundingClientRect().height>1);
  const row=rows.find(node=>node.dataset.historyEntry===state.entry),box=row?.getBoundingClientRect();
  const misplaced=[...document.querySelectorAll('[data-history-edge-loading],[data-history-controls]')].filter(node=>node.getClientRects().length&&!node.closest('[data-history-boundary]')).length;
  return{anchorPresent:!!row,anchorDelta:box?box.top-bounds.top-state.top:null,fixedDimensions:!!box&&Math.abs(box.height-state.rowHeight)<=.5&&Math.abs(bounds.width-state.width)<=.5&&Math.abs(bounds.height-state.height)<=.5,
   selectionPresent:state.hadSelection,selectionCurrentEmpty:!(document.getSelection()?.toString()),selectionPreserved:!state.hadSelection||(document.getSelection()?.toString()??'')===state.selected,bodyClears:state.bodyClears,manualRetries:state.manualRetries,misplacedReadControls:misplaced,
   failureSides:[...document.querySelectorAll('[data-history-boundary]')].filter(node=>node.querySelector('[role=alert]')&&node.getClientRects().length).map(node=>node.dataset.historyBoundary),
   loadedRows:rows.length};
 });
}
export async function scrollLoadedRoundtrip(page,{steps=5,pixels=100}={}){
 const view=page.locator('[data-chat-scroll]:visible').first();await view.hover();
 for(const direction of [1,-1])for(let index=0;index<steps;index++){await page.mouse.wheel(0,direction*pixels);await delay(100);}
 await delay(350);
}
export async function selectVisibleReadingWord(page){
 const point=await page.evaluate(()=>{
  const view=[...document.querySelectorAll('[data-chat-scroll]')].find(node=>node.getClientRects().length);if(!view)throw Error('no real reading viewport');
  const bounds=view.getBoundingClientRect(),room=parseFloat(view.closest('[data-session-screen],[data-chat-surface]')?.style.getPropertyValue('--chat-composer-room'))||0,top=bounds.top+30,bottom=bounds.bottom-room-30;
  // Query the native caret at visible points instead of constructing a Range
  // for every character/line of a multi-megabyte source record.
  for(const y of [.35,.65,.2,.8])for(const x of [.5,.35,.65,.2]){
   const px=bounds.left+bounds.width*x,py=top+(bottom-top)*y;
   const caret=document.caretPositionFromPoint?.(px,py),range=caret?null:document.caretRangeFromPoint?.(px,py),node=caret?.offsetNode??range?.startContainer,offset=caret?.offset??range?.startOffset;
   if(node?.nodeType!==Node.TEXT_NODE)continue;
   const row=node.parentElement?.closest('[data-history-row][data-history-entry]');if(!row||!view.contains(row)||row.hasAttribute('data-history-space'))continue;
   for(const delta of [0,-1,1,-2,2]){
    const at=offset+delta;if(at<0||at>=node.length||!node.textContent[at]?.trim())continue;
    const letter=document.createRange();letter.setStart(node,at);letter.setEnd(node,at+1);const box=letter.getBoundingClientRect();
    if(box.height>0&&box.width>0&&box.top>top&&box.bottom<bottom)return{x:box.x+box.width/2,y:box.y+box.height/2};
   }
  }
  throw Error('no visible source text for native selection');
 });
 await page.mouse.dblclick(point.x,point.y);assert(await page.evaluate(()=>!!document.getSelection()?.toString()),'native double click did not select text');
}
const constrained=new Set(['weak-network','single-read-failure','persistent-read-failure','index-wait','tools-three-failures']);
function verifyCondition(kind,evidence){
 assert(evidence&&evidence.observedRequests>0,'condition has no measured real requests');
 if(kind==='weak-network')assert(['http-proxy','quic-netem','link-throttle'].includes(evidence.layer)&&evidence.delayedRequests>0&&evidence.minDelayMs>0,'weak network was not observed');
 if(kind==='single-read-failure')assert.equal(evidence.failedRequests,1,'single-read failure must be exactly one real failed request');
 if(kind==='persistent-read-failure'||kind==='tools-three-failures')assert(evidence.failedRequests>=3,'three real failures were not observed');
 if(kind==='index-wait')assert(evidence.pendingResponses>0,'real index pending was not observed');
}

/** open/exercise/settle manipulate the real UI or isolated original-source
 * provider. Missing weak-network/failure control is blocked, never a pass.
 * anchorPolicy=preserve covers fixed-size prepend/append/revisit. Movement and
 * cross-session cancellation must declare anchorPolicy=movement explicitly. */
export async function checkInstalledReadingPath(page,{out,build,isolatedHomeId,name,kind,repetitions=30,open,exercise=scrollLoadedRoundtrip,settle,condition,memory,diagnostics,verify,anchorPolicy='preserve',bodyPolicy='preserve',selectionPolicy='preserve',requireSelection=false,expectCacheHits=false,expectEviction=false,allowResets=false,allowFailureBoundary=false,automaticRecovery=false,firstRead='initial-in-this-WebView'}){
 safeName(name);assert(repetitions>=30,'release reading paths require at least 30 rounds');assert(open&&settle,'supply real UI open and settle hooks');assert(['preserve','movement'].includes(anchorPolicy));assert(['preserve','replace'].includes(bodyPolicy));assert(['preserve','clear'].includes(selectionPolicy));
 const context=await installedPage(page,build);await assertIsolatedHome(page,isolatedHomeId);await mkdir(out,{recursive:true});
 if(constrained.has(kind)&&!(condition?.enter&&condition?.leave&&condition?.applied)){
  const blocked={name,kind,status:'blocked',reason:'missing real source/network condition hooks',build,context};await writeFile(join(out,name+'-result.json'),JSON.stringify(blocked,null,2));return blocked;
 }
 const beforeBackend=anonymousStages(await diagnostics?.()),capture=await startCapture(page),rounds=[];let trace,error;
 await delay(10_000);const baselineEnd=await rendererNow(page);
 try{
  for(let iteration=0;iteration<repetitions;iteration++){
   const beforeMemory=await memorySnapshot(page,memory),started=await rendererNow(page);let entered=false;
   try{
    await open(page,{iteration});await settle(page,{iteration,phase:'opened'});await page.evaluate(()=>document.fonts.ready);const openedAt=await rendererNow(page);
    if(requireSelection)await selectVisibleReadingWord(page);
    const anchor=await readingCheckpoint(page,{requireSelection});
    const exerciseStarted=await rendererNow(page);
    if(condition){await condition.enter({iteration,page});entered=true;}
    await exercise(page,{iteration,capture:()=>capture.collect(),checkpoint:()=>readingCheckpoint(page,{requireSelection}),facts:()=>readingFacts(page)});
    const duringCondition=entered?await readingFacts(page):null;
    if(kind==='persistent-read-failure')assert(duringCondition?.failureSides.length>0,'persistent failure has no local missing-side control');
    if(entered){await condition.leave({iteration,page});entered=false;}
    await settle(page,{iteration,phase:'after-exercise'});
    const facts=await readingFacts(page),conditionEvidence=condition?await condition.applied({iteration,page}):null;
    if(constrained.has(kind))verifyCondition(kind,conditionEvidence);
    assert.equal(facts.misplacedReadControls,0,'history controls overlay read text');if(bodyPolicy==='preserve')assert.equal(facts.bodyClears,0,'the loaded reading body disappeared');else assert(facts.loadedRows>0,'the replacement conversation has no loaded history');
    if(selectionPolicy==='preserve')assert(facts.selectionPreserved,'reading lost its selection');else assert(facts.selectionCurrentEmpty,'a previous conversation selection survived replacement');
    if(anchorPolicy==='preserve'){assert(facts.fixedDimensions,'the measured body/viewport dimensions changed');assert(facts.anchorPresent&&Math.abs(facts.anchorDelta)<=1,'fixed-size reading anchor moved more than 1 CSS pixel');}
    if(!allowFailureBoundary)assert.equal(facts.failureSides.length,0,'history did not recover its missing side');
    if(automaticRecovery)assert.equal(facts.manualRetries,0,'recovery required a manual retry');
    const proof=await verify?.(page,{iteration,facts,conditionEvidence});
    rounds.push({iteration,started,openedAt,exerciseStarted,proof,ended:await rendererNow(page),anchor,facts,duringCondition,condition:conditionEvidence,memoryBefore:beforeMemory,memoryAfter:await memorySnapshot(page,memory)});
    await capture.collect();
   }finally{if(entered)await condition.leave({iteration,page});await page.evaluate(()=>{window.__khorReadingCheckpoint?.dispose();delete window.__khorReadingCheckpoint;}).catch(()=>{});}
  }
 }catch(failure){error=failure;}finally{trace=await capture.stop();}
 const metrics=summarizeReading(trace,{baselineEnd,rounds}),backend={before:beforeBackend,after:anonymousStages(await diagnostics?.())};
 if(!error)try{
  validateReadingMetrics(metrics,{repetitions,allowResets,expectCacheHits,expectEviction});
 }catch(failure){error=failure;}
 const result={schema:1,name,kind,build,context,status:error?'failed':'passed',reason:error?String(error.message??error):undefined,firstRead,initialReadyMs:rounds.length?rounds[0].openedAt-rounds[0].started:null,revisitReadyMs:stats(rounds.slice(1).map(round=>round.openedAt-round.started)),memoryMeasured:rounds.some(round=>round.memoryAfter.support.rendererHeap||round.memoryAfter.support.process),
  scope:'renderer callbacks; missing-page wait and initial view are separate from loaded-frame windows; compositor video remains separate',metrics,rounds,backend};
 await writeFile(join(out,name+'-trace.json'),JSON.stringify({build,baselineEnd,...trace},null,2));await writeFile(join(out,name+'-result.json'),JSON.stringify(result,null,2));
 if(error){await page.screenshot({path:join(out,name+'-failure.png')}).catch(()=>{});throw error;}
 return result;
}
