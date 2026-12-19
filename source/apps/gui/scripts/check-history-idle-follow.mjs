import {readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {pathToFileURL} from 'node:url';
import assert from 'node:assert/strict';
const dir=mkdtempSync(join(process.env.KHOR_TEST_TMP??tmpdir(),'khor-idle-follow-'));
try{
 for(const name of ['read-performance','history-message-cache','history-page-cache','history-window','history-source','history-read-retry','history-reader']){
  const js=stripTypeScriptTypes(readFileSync('src/lib/'+name+'.ts','utf8'),{mode:'strip'}).replace(/from '(\.\/(?:history-[a-z-]+|read-performance))'/g,"from '$1.mjs'");writeFileSync(join(dir,name+'.mjs'),js);
 }
 const {historyReader}=await import(pathToFileURL(join(dir,'history-reader.mjs')).href);
 const {receiveHistoryPage}=await import(pathToFileURL(join(dir,'history-window.mjs')).href);
 const page=(entries=[],extra={})=>({entries:entries.map(key=>({key,frame:{kind:'note'}})),older:'past',newer:'tip',encoded_bytes:100,has_more:false,reset:false,references:[],...extra});
 const original=receiveHistoryPage({pages:[],older:null,newer:null,latest:true},page(['tail']),'tail');
 assert.equal(receiveHistoryPage(original,page(),'newer'),original,'unchanged empty follow retains the exact window');
 assert.notEqual(receiveHistoryPage(original,page([],{newer:'next'}),'newer'),original,'empty cursor progress is observable');
 assert.notEqual(receiveHistoryPage(original,page([],{reset:true}),'newer'),original,'empty reset retires the old window');
 assert.throws(()=>receiveHistoryPage(original,page([],{encoded_bytes:999999}),'newer'),/budget/,'empty-page fast path cannot bypass validation');
 const settle=async()=>{for(let i=0;i<12;i++)await Promise.resolve();};
 const fixture=()=>{
  const changes=[],requests=[],timers=new Map();let serial=0;
  const clock={schedule(run,ms){assert([700,1400,2800,5000].includes(ms),'existing live/error backoff is unchanged');timers.set(++serial,run);return serial},cancel(id){timers.delete(id)}};
  const reader=historyReader({page(cursor,newer,signal){if(!requests.length){requests.push({cursor,newer,signal});return Promise.resolve(page(['tail']))}return new Promise((resolve,reject)=>requests.push({cursor,newer,signal,resolve,reject}))},dispose(){}},s=>changes.push(s),()=>true,clock,true);
  return{reader,changes,requests,async poll(){const [id,run]=[...timers][0];assert(run,'live follow remains scheduled');timers.delete(id);run();await settle();return requests.at(-1)}};
 };
 const f=fixture();await f.reader.start();assert.equal(f.changes[0].busy,true,'initial load remains visible');const ready=f.changes.at(-1),count=f.changes.length;
 let read=await f.poll();assert.equal(f.changes.length,count,'quiet automatic pending does not publish busy');read.resolve(page());await settle();assert.equal(f.changes.length,count,'unchanged automatic completion does not rerender');
 read=await f.poll();read.resolve(page([],{newer:'next'}));await settle();assert.equal(f.changes.length,count+1,'cursor progress is published');assert.equal(f.changes.at(-1).window.newer,'next');
 read=await f.poll();read.resolve(page(['append'],{older:'next',newer:'after-append'}));await settle();assert(f.changes.at(-1).window.pages.some(p=>p.entries.some(e=>e.key==='append')),'real new content is admitted');
 read=await f.poll();const beforeBlocked=f.changes.length;assert.equal(f.reader.older(()=>true),null,'blocked reader gesture remains armed');assert.equal(f.changes.length,beforeBlocked+1);assert.equal(f.changes.at(-1).busy,true,'a blocked real gesture gets an observable completion edge');read.resolve(page([],{newer:'after-append'}));await settle();assert.equal(f.changes.at(-1).busy,false);assert.equal(f.changes.length,beforeBlocked+2);
 const older=f.reader.older(()=>true);assert(older,'reader gesture can retry after quiet IO');read=f.requests.at(-1);assert.equal(read.newer,false);read.resolve(page(['older'],{older:null,newer:'past'}));await older;assert.equal(f.changes.at(-1).busy,false);
 await f.reader.dispose();
 const e=fixture();await e.reader.start();read=await e.poll();read.reject(Error('source unavailable permanently'));await settle();assert(e.changes.at(-1).error,'real source errors remain visible');assert.equal(e.changes.at(-1).busy,false);
 const refusedReads=e.requests.length;e.reader.wake();e.reader.resume();await settle();assert.equal(e.requests.length,refusedReads,'permanent errors do not automatically run another read');assert(e.changes.at(-1).error);
 const manual=e.reader.retry();await settle();assert.equal(e.changes.at(-1).error,null,'an explicit retry clears the old error visibly');read=e.requests.at(-1);read.resolve(page());await manual;assert.equal(e.changes.at(-1).error,null);await e.reader.dispose();
 const r=fixture();await r.reader.start();read=await r.poll();read.resolve(page([],{reset:true,newer:'reset-tip'}));await settle();assert.equal(r.changes.at(-1).reset,true);assert.equal(r.changes.at(-1).window.pages[0].entries.length,0);await r.reader.dispose();
 const p=fixture();await p.reader.start();const stale=await p.poll(),positioning=p.reader.at('different-location');assert(stale.signal.aborted,'explicit navigation cancels the quiet request');p.requests.at(-1).resolve(page(['positioned'],{newer:'positioned-tip'}));await positioning;stale.resolve(page(['late-old-tail']));await settle();assert.equal(p.changes.at(-1).window.pages[0].entries[0].key,'positioned','late quiet completion cannot reclaim another route');await p.reader.dispose();
 const a=fixture();await a.reader.start();read=await a.poll();read.reject(Object.assign(Error('authority retired'),{status:403}));await settle();assert.equal(a.changes.at(-1).authorityChanged,true);assert.equal(a.changes.at(-1).window.pages.length,0,'quiet polling still immediately purges a retired authority');await a.reader.dispose();
 assert.equal(ready.window.pages[0].entries[0].key,'tail','later reads do not mutate the original state');
 console.log('PASS idle follow: unchanged windows stay silent, cursor/data/reset/error changes publish and blocked real gestures retain their completion edge');
}finally{rmSync(dir,{recursive:true,force:true})}
