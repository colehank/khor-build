// Real production effect body with deterministic hook/timer/transport seams.
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import assert from 'node:assert/strict';
const read=p=>readFileSync('src/'+p,'utf8');
const helpers=read('lib/history-tools.ts').split('\n').filter(s=>/^export (const toolPosition|function toolReferences)/.test(s)).join('\n');
const retry=read('lib/history-read-retry.ts');
const hook=read('hooks/use-history-tools.ts').replace(/^import .*$/gm,'');
const js=stripTypeScriptTypes((helpers+'\n'+retry+'\n'+hook).replace(/^export /gm,''));
const load=new Function('useState','useMemo','useEffect','useHistoryForeground','historyApi','window',js+'\nreturn useHistoryTools;');
const cells=[];let slot=0,cleanup,attempts=0,mount=true,done=Promise.withResolvers();
const recovery=[];
const source={activity:async(_snapshot,query)=>{
 attempts++;
 if(attempts<=3)throw Error('document transfer state busy');
 return {read:{state:'ready'},tools:[{summary:{selected:query.positions[0],group:{count:7,latest:{title:'fixture'}}}}]};
},dispose(){done.resolve()}};
const hookCall=load(initial=>{const i=slot++;if(!(i in cells))cells[i]=initial;return[cells[i],next=>{cells[i]=typeof next==='function'?next(cells[i]):next}]},f=>f(),f=>{if(mount)cleanup=f()},()=>true,()=>source,
 {setTimeout(fn,delay){if(delay<5000)queueMicrotask(fn);else recovery.push({fn,delay});return recovery.length},clearTimeout(){}});
const render=()=>{slot=0;return hookCall('fixture','binding','snapshot',0,[{who:'tool',historyRecords:[{record:{start:25,end:70}}]}],100)};
assert.equal(render().pending,true,'do not present the first loaded page as a count while metadata is pending');
await done.promise;mount=false;
assert.equal(render().pending,false,'after retries the explicit partial count is useful');
assert.equal(attempts,3);assert.equal(render().unavailable,true,'exhausted source explicitly permits a labelled loaded-range fallback');
assert.equal(recovery.length,1);assert.equal(recovery[0].delay,5000);
recovery[0].fn();cleanup();done=Promise.withResolvers();mount=true;
render();await done.promise;mount=false;
assert.equal(attempts,4,'recovery makes one foreground read rather than another immediate retry burst');
const state=render();assert.equal(state.pending,false);assert.equal(state.unavailable,false);assert.equal(state.tools.get('25:70:0').summary.group.count,7);cleanup();
console.log('PASS tool summaries: three transient failures become partial state, one bounded automatic recovery restores count and latest');

// A scroll commit must not invalidate the transcript just because either
// hook had no new metadata. Exercise the projection used by ChatView.
const recordHook=stripTypeScriptTypes(read('hooks/use-record-tools.ts').replace(/^import .*$/gm,'').replace(/^export /gm,''));
const chat=read('views/ChatView.tsx');
const project=chat.slice(chat.indexOf('  const items=useMemo(()=>rawItems.map'),chat.indexOf('  const attachments=useMemo(()=>messageAttachments(items)'));
assert(project.includes('recordTools.patches'));
const renderHooks=Function('useMemo','useState','useRef','useLayoutEffect','useEffect','useHistoryForeground',
 js+'\n'+recordHook+'\n'+`
 return (owner,refs,opened,rawItems,sourceBytes)=>{
   const recordTools=useRecordTools(owner,refs,opened);
   const {tools:toolIndex}=useHistoryTools(owner,'binding','snapshot',1,rawItems,sourceBytes);
   ${stripTypeScriptTypes(project)}
   return {...recordTools,toolIndex,items};
 };`);
{
 const slots=[];
 let index=0,pending=[];
 const changed=(i,deps)=>!slots[i]||deps.some((value,j)=>!Object.is(value,slots[i].deps[j]));
 const memo=(factory,deps)=>{
   const i=index++;
   if(changed(i,deps))slots[i]={deps,value:factory()};
   return slots[i].value;
 };
 const useState=initial=>{
   const i=index++;
   slots[i]??={value:typeof initial==='function'?initial():initial};
   return [slots[i].value,next=>{slots[i].value=typeof next==='function'?next(slots[i].value):next}];
 };
 const useRef=value=>slots[index++]??={current:value};
 const layout=(fn,deps)=>{
   const i=index++;
   if(changed(i,deps))pending.push(()=>{slots[i]={deps};fn()});
 };
 const execute=renderHooks(memo,useState,useRef,layout,()=>{},()=>false);
 const raw=Array.from({length:1664},()=>({who:'user'}));
 const none=[],closed=new Set();
 const render=(owner,refs=none,opened=closed,commit=true)=>{
   const before=slots.slice();
   index=0;pending=[];
   const result=execute(owner,refs,opened,raw,0);
   if(commit)pending.forEach(apply=>apply());
   else slots.splice(0,slots.length,...before);
   return result;
 };
 const first=render('demo');
 const invalidations={tools:0,patches:0,items:0};
 for(let n=0;n<30;n++){
   const row=render('demo');
   if(row.toolIndex!==first.toolIndex)invalidations.tools++;
   if(row.patches!==first.patches)invalidations.patches++;
   if(row.items!==first.items)invalidations.items++;
 }
 assert.deepEqual(invalidations,{tools:0,patches:0,items:0},'unchanged tool facts must retain the projected items');
 const ref={start:4,end:11},refs=[ref],opened=new Set(['t']);
 const active=render('demo',refs);
 const full={who:'tool',id:'t',status:'done',title:'visible'};
 render('interrupted',none,closed,false);
 active.offer('demo',ref,[full],true);
 const loaded=render('demo',refs);
 assert.equal(loaded.patches.get('t'),full,'discarded renders cannot reject a committed source');
 assert.notEqual(loaded.items,active.items);
 const expanded=render('demo',refs,opened);
 assert(expanded.requested.has('4:11:record'));
 assert.equal(expanded.items,loaded.items);
 expanded.offer('demo',ref,[full],false);
 assert.deepEqual(render('demo',refs).patches.get('t'),{id:'t',status:'done'});
 assert.equal(render('demo').patches.size,0,'evicting records drops the patch');
 active.offer('demo',ref,[full],true);
 assert.equal(render('demo',refs).patches.size,0,'late evicted source cannot be resurrected');
 render('other',refs);
 active.offer('demo',ref,[full],true);
 assert.equal(render('other',refs).patches.size,0,'old owners cannot publish after a switch');
 console.log('PASS 30 unchanged renders retained 1664 projected items, verified eviction and ownership');
}
