// Production checkpoint/facts with controlled DOM geometry only. Does not
// claim an installed renderer, real selection or frame-performance result.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
const file=process.env.KHOR_READING_SOURCE??new URL('./installed-gui/reading-performance.mjs',import.meta.url),source=await readFile(file,'utf8');
const start=source.indexOf('export async function readingCheckpoint'),end=source.indexOf('export async function scrollLoadedRoundtrip',start);assert(start>=0&&end>start);
const {readingCheckpoint,readingFacts}=new Function(source.slice(start,end).replaceAll('export ','')+';return {readingCheckpoint,readingFacts};')();
const saved=Object.fromEntries(['document','window','MutationObserver'].map(key=>[key,Object.getOwnPropertyDescriptor(globalThis,key)]));
let rows=[],changed;const listeners=new Set(),bounds={top:50,bottom:650,left:0,right:800,width:800,height:600};
const row=(entry,top,height,{space=false,key}={})=>({dataset:{historyEntry:entry,...(key?{historyKey:key}:{})},childElementCount:height>1&&!space?1:0,rect:{top,bottom:top+height,height,width:760},getBoundingClientRect(){return{...this.rect}},hasAttribute:name=>name==='data-history-row'||space&&name==='data-history-space'});
const record=row('large-source:0',-200,1200),composer=row('covered-by-composer:0',560,100),placeholder=row('unmeasured:0',100,1),space=row('virtual-space:0',100,100,{space:true});
rows=[space,placeholder,composer,record];
const list={get children(){return rows}};
const view={isConnected:true,getBoundingClientRect:()=>({...bounds}),getClientRects:()=>[bounds],closest:()=>({style:{getPropertyValue:()=> '120px'}}),querySelectorAll:selector=>selector==='[data-history-row][data-history-entry]'?rows:[],querySelector:selector=>selector==='[data-virtual-list]'?list:null};
globalThis.window={};globalThis.document={querySelectorAll:selector=>selector==='[data-chat-scroll]'?[view]:[],getSelection:()=>null,addEventListener:(_name,callback)=>listeners.add(callback),removeEventListener:(_name,callback)=>listeners.delete(callback)};
globalThis.MutationObserver=class{constructor(callback){changed=callback}observe(){}disconnect(){}};
const page={evaluate:async(run,args)=>run(args)};
try{
 const checkpoint=await readingCheckpoint(page);assert.equal(checkpoint.rowHeight,1200,'large records need no inner data-history-key');
 assert.equal(window.__khorReadingCheckpoint.state.entry,'large-source:0','do not choose a spacer, one-pixel placeholder or content behind the composer');
 let facts=await readingFacts(page);assert(facts.anchorPresent&&facts.fixedDimensions);assert.equal(facts.anchorDelta,0);assert.equal(facts.loadedRows,2);
 assert(!JSON.stringify({checkpoint,facts}).includes('large-source'),'reports contain measurements, not source identity');
 bounds.top+=40;bounds.bottom+=40;record.rect.top+=40;record.rect.bottom+=40;assert.equal((await readingFacts(page)).anchorDelta,0,'anchor coordinates belong to their reading viewport');
 record.rect.top+=1;record.rect.bottom+=1;assert.equal((await readingFacts(page)).anchorDelta,1);
 rows=[row('different-source:0',record.rect.top,1200)];facts=await readingFacts(page);assert(!facts.anchorPresent&&facts.anchorDelta===null,'a missing source entry must not retarget another row');
 rows=[space,placeholder];changed();facts=await readingFacts(page);assert.equal(facts.loadedRows,0);assert.equal(facts.bodyClears,1);
 rows=[row('ordinary-source:0',150,80,{key:'ordinary-message'})];await readingCheckpoint(page);facts=await readingFacts(page);assert(facts.anchorPresent&&facts.fixedDimensions);
 window.__khorReadingCheckpoint.dispose();assert.equal(listeners.size,0);
}finally{for(const [key,descriptor]of Object.entries(saved))if(descriptor)Object.defineProperty(globalThis,key,descriptor);else delete globalThis[key];}
console.log('PASS source-row reading anchors: large records, spacers/composer exclusion, viewport coordinates and no missing-anchor fallback (not native acceptance)');
