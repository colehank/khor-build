// Anonymous event-driven geometry. Never changes scrolling, layout or callbacks.
import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';

export function railLayoutReady(previous,current){
 return!!previous&&previous.ready&&current.ready&&previous.signature===current.signature&&current.at-current.changedAt>=1500;
}
export function installRailLayout(){
 if(window.__rc44RailLayout)throw Error('previous layout diagnostic is still active');
 const view=[...document.querySelectorAll('[data-chat-scroll]')].find(node=>node.getClientRects().length),rail=[...document.querySelectorAll('[data-chat-turn-index]')].find(node=>node.getClientRects().length);
 if(!view||!rail)throw Error('real conversation and rail required');
 let baseline=null,signature='',changedAt=performance.now(),revision=0,scrollRevision=0,scrollEndRevision=0,layoutRevision=0,frame=0,dropped=0;
 const ids=new Map();let serial=0;const ordinal=value=>{if(!value)return 0;if(!ids.has(value))ids.set(value,++serial);return ids.get(value);};
 const observations=[];
 const capture=reasonCode=>{
  const bounds=view.getBoundingClientRect(),room=parseFloat(view.closest('[data-session-screen],[data-chat-surface]')?.style.getPropertyValue('--chat-composer-room'))||0;
  const rows=[...view.querySelectorAll('[data-history-row][data-history-entry]')].filter(row=>!row.hasAttribute('data-history-space'));
  const geometry=rows.map(row=>{const r=row.getBoundingClientRect();return{row,entry:row.dataset.historyEntry,top:r.top-bounds.top,height:r.height,visible:r.height>0&&r.top<bounds.bottom-room-30&&r.bottom>bounds.top+30};});
  const chosen=baseline?geometry.find(row=>row.entry===baseline.entry):geometry.find(row=>row.visible&&row.row.textContent.trim());
  const active=rail.querySelector('[aria-current=location]')?.dataset.turnIndexEntry;
  const pendingContent=view.querySelectorAll('[aria-busy=true]').length,pendingRail=rail.querySelectorAll('[aria-busy=true]').length,dragging=!!document.querySelector('[data-history-scrollbar][data-dragging]');
  const pendingVisibleEmpty=geometry.filter(row=>row.visible&&!row.row.textContent.trim()&&!row.row.querySelector('img,canvas,video,audio')).length;
  const ready=!!chosen?.visible&&!!active&&!pendingContent&&!pendingRail&&!pendingVisibleEmpty&&!dragging&&document.fonts.status==='loaded';
  const next=JSON.stringify([view.scrollTop,view.scrollHeight,view.clientHeight,bounds.width,bounds.height,active,pendingContent,pendingRail,pendingVisibleEmpty,dragging,document.fonts.status,
   geometry.map(row=>[row.entry,row.top,row.height])]);
  const at=performance.now();if(next!==signature){signature=next;changedAt=at;revision++;}
  const sample={at,reasonCode,fixed:!!baseline,scrollTop:view.scrollTop,scrollHeight:view.scrollHeight,clientHeight:view.clientHeight,viewportWidth:bounds.width,viewportHeight:bounds.height,
   anchorOrdinal:ordinal(chosen?.entry),anchorPresent:!!chosen,anchorVisible:!!chosen?.visible,anchorTop:chosen?.top??null,anchorHeight:chosen?.height??null,
   activeOrdinal:ordinal(active),sourceRows:rows.length,visibleRows:geometry.filter(row=>row.visible).length,tickCount:rail.querySelectorAll('[data-turn-index-entry]').length,
   pendingContent,pendingRail,pendingVisibleEmpty,dragging,fontsReady:document.fonts.status==='loaded',scrollRevision,scrollEndRevision,layoutRevision,revision,ready};
  if(observations.length<1024)observations.push(sample);else{observations[1023]=sample;dropped++;}
  return{...sample,signature,changedAt};
 };
 const schedule=code=>{if(frame)return;frame=requestAnimationFrame(()=>{frame=0;capture(code);});};
 const scroll=()=>{scrollRevision++;schedule(2);},end=()=>{scrollEndRevision++;schedule(3);};
 view.addEventListener('scroll',scroll,{passive:true});view.addEventListener('scrollend',end,{passive:true});
 const resize=new ResizeObserver(()=>{layoutRevision++;schedule(4);});resize.observe(view);if(view.firstElementChild)resize.observe(view.firstElementChild);
 const mutation=new MutationObserver(()=>schedule(5));
 mutation.observe(view,{childList:true,subtree:true,attributes:true,attributeFilter:['aria-busy','data-index']});mutation.observe(rail,{attributes:true,subtree:true,attributeFilter:['aria-current','aria-busy']});
 window.__rc44RailLayout={sample:()=>capture(1),fix:()=>{
  const rows=[...view.querySelectorAll('[data-history-row][data-history-entry]')],bounds=view.getBoundingClientRect(),room=parseFloat(view.closest('[data-session-screen],[data-chat-surface]')?.style.getPropertyValue('--chat-composer-room'))||0;
  const row=rows.find(row=>{const r=row.getBoundingClientRect();return !row.hasAttribute('data-history-space')&&!!row.textContent.trim()&&r.height>0&&r.top<bounds.bottom-room-30&&r.bottom>bounds.top+30;});
  if(!row)throw Error('no fixed source anchor');baseline={entry:row.dataset.historyEntry,top:row.getBoundingClientRect().top-bounds.top};capture(6);return baseline;
 },stop:()=>{capture(7);cancelAnimationFrame(frame);resize.disconnect();mutation.disconnect();view.removeEventListener('scroll',scroll);view.removeEventListener('scrollend',end);delete window.__rc44RailLayout;return{observations,dropped};}};
 capture(0);
}
export async function observeRailLayout(page,{out,name,phaseCode}){
 await page.evaluate(installRailLayout);let prior,settled=false,anchor,waitMs=0;const began=performance.now();
 let saved;
 const save=()=>saved??=(async()=>{const value=await page.evaluate(()=>window.__rc44RailLayout?.stop());const durationMs=performance.now()-began;await writeFile(join(out,'rail-layout-'+name+'-'+phaseCode+'.json'),JSON.stringify({schema:1,phaseCode,waitMs:settled?waitMs:durationMs,durationMs,settled,...value}));})();
 const wait=async()=>{const waited=performance.now();
  while(true){
   const current=await page.evaluate(()=>window.__rc44RailLayout.sample());
   if(railLayoutReady(prior,current)){settled=true;waitMs=performance.now()-began;anchor=await page.evaluate(()=>window.__rc44RailLayout.fix());break;}
   assert(performance.now()-waited<20_000,'actual reading geometry/current/pending content did not settle');prior=current;await delay(250);
  }
  return anchor;
 };
 return{wait,finish:save};
}
export async function waitRailLayout(page,options){
 const layout=await observeRailLayout(page,options);
 try{return{anchor:await layout.wait(),finish:layout.finish};}catch(error){await layout.finish().catch(()=>{});throw error;}
}
