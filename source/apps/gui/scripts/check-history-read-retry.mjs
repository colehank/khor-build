// Source-only regression: production reader, real cancellation, synthetic IO.
import {readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {pathToFileURL} from 'node:url';
import {setImmediate as tick} from 'node:timers/promises';
import assert from 'node:assert/strict';
const dir=mkdtempSync(join(process.env.KHOR_TEST_TMP??tmpdir(),'khor-read-retry-'));
try{
 for(const name of ['read-performance','history-message-cache','history-page-cache','history-window','history-source','history-read-retry','history-reader']){
  const js=stripTypeScriptTypes(readFileSync('src/lib/'+name+'.ts','utf8'),{mode:'strip'}).replace(/from '(\.\/(?:history-[a-z-]+|read-performance))'/g,"from '$1.mjs'");
  writeFileSync(join(dir,name+'.mjs'),js);
 }
 const {historyReader}=await import(pathToFileURL(join(dir,'history-reader.mjs')).href);
 const {readHistoryWithRetry}=await import(pathToFileURL(join(dir,'history-read-retry.mjs')).href);
 const page=old=>({entries:[{key:old?'past':'tail',frame:{kind:'note'}}],older:old?null:'before',newer:old?'before':'tip',encoded_bytes:100,has_more:false,reset:false,references:[]});
 for(const mode of ['prefetch-success','failure-before-wait','failure-during-wait','persistent']){
  let state,reads=0;const request=Promise.withResolvers();
  const reader=historyReader({page:async(cursor)=>{reads++;if(cursor===null)return page(false);if(reads===2)return request.promise;if(mode==='persistent')throw Error('document transfer state busy');return page(true);},dispose(){}},s=>state=s,()=>true,{schedule(){return 1},cancel(){}},false);
  await reader.start();const original=state.window;
  reader.prefetch('older');let loading;
  if(mode!=='failure-before-wait')loading=reader.older();
  if(mode==='prefetch-success')request.resolve(page(true));else request.reject(Error('document transfer state busy'));
  await tick();if(mode==='failure-before-wait')loading=reader.older();await loading;
  if(mode==='persistent'){assert.equal(reads,3);assert.strictEqual(state.window,original);assert.equal(state.errorDirection,'older');assert(state.error);}
  else {assert.equal(state.error,null);assert.deepEqual(state.window.pages.flatMap(p=>p.entries.map(e=>e.key)),['past','tail']);assert.equal(reads,mode==='prefetch-success'?2:3);}
  await reader.dispose();
 }
 for(const error of [Object.assign(new Error('changed'),{name:'BackendReadChanged'}),Object.assign(new Error('forbidden'),{status:403}),new Error('read-generation-changed: fresh identity required')]){
  let state,reads=0,disposed=0;
  const reader=historyReader({page:async()=>{if(++reads===1)return page(false);throw error},dispose(){disposed++;return Promise.resolve()}},s=>state=s,()=>true,{schedule(){return 1},cancel(){}},true);
  await reader.start();assert(state.loaded);await reader.newer();
  assert.equal(state.authorityChanged,true);assert.equal(state.loaded,false);assert.equal(state.window.pages.length,0);
  reader.resume();await reader.retry();await reader.latest(true);assert.equal(reads,2,'retired source cannot be reused before fresh authority resolution');assert(disposed>0);
  await reader.dispose();
 }
 for(const message of ['permission denied','source changed','unreadable history']){
  let reads=0;await assert.rejects(readHistoryWithRetry(async()=>{reads++;throw Error(message)},new AbortController().signal));assert.equal(reads,1);
 }
 // A demanded historical page owns recovery independently of live-tail
 // permission. Leaving the tail must not strand a transient missing side.
 for(const watch of [true,false]){
  let state,follow=true,olderReads=0,serial=0;const timers=new Map(),last=Promise.withResolvers();
  const clock={schedule(run,delay){const id=++serial;timers.set(id,{run,delay});return id;},cancel(id){timers.delete(id)}};
  const middle={...page(false),entries:[{key:'middle',frame:{kind:'note'}}],older:'gap',newer:'middle-end'};
  const reader=historyReader({page:async cursor=>{
   if(cursor===null)return page(false);if(cursor==='position')return middle;
   assert.equal(cursor,'gap');if(++olderReads<=3)throw Error('connection reset');return olderReads===4?last.promise:page(true);
  },dispose(){}},s=>state=s,()=>follow,clock,watch);
  await reader.start();follow=false;await reader.at('position');assert.equal(state.window.latest,false);
  const original=state.window;await reader.older();assert.equal(olderReads,2);assert.strictEqual(state.window,original);assert.equal(state.errorDirection,'older');
  assert(timers.size>0,'a failed demanded historical read needs an automatic recovery timer even without live following');
  reader.pause();assert.equal(timers.size,0,'hidden/paused readers must cancel recovery');reader.resume();assert(timers.size>0);
  const [id,job]=[...timers][0];timers.delete(id);assert(job.delay>=700&&job.delay<=5000);job.run();
  await new Promise(resolve=>setTimeout(resolve,150));assert.equal(olderReads,4,'the exact missing cursor is retried with one fresh bounded burst');assert.strictEqual(state.window,original,'recovery cannot erase loaded content');
  if(!watch){
   reader.pause();assert.equal(timers.size,0);last.resolve(page(true));await tick();assert.strictEqual(state.window,original,'late recovery cannot publish while paused');
   reader.resume();const [nextId,next]=[...timers][0];assert(next);timers.delete(nextId);next.run();await tick();assert.equal(olderReads,5,'resume retains a demand interrupted during recovery');
  }else{last.resolve(page(true));await tick();}
  assert.equal(state.error,null);assert.deepEqual(state.window.pages.flatMap(p=>p.entries.map(e=>e.key)),['past','middle']);
  await reader.dispose();assert.equal(timers.size,0);
 }
 {
  let state,older=0,newer=0,wanted=true,serial=0;const timers=new Map();
  const clock={schedule(run,delay){const id=++serial;timers.set(id,{run,delay});return id;},cancel(id){timers.delete(id)}};
  const fire=async()=>{const [id,job]=[...timers][0];assert(job);timers.delete(id);job.run();await tick();};
  const reader=historyReader({page:async(cursor,isNewer)=>{
   if(cursor===null)return page(false);
   if(isNewer){newer++;return{...page(false),entries:[]};}
   if(++older<=2)throw Error('connection reset');return page(true);
  },dispose(){}},s=>state=s,()=>true,clock,true);
  await reader.start();const original=state.window;await reader.older(()=>wanted);assert(state.error);
  const deadline=[...timers.keys()][0];reader.resume();reader.wake();await tick();assert.equal(newer,0,'live follow cannot steal a failed missing side');assert.equal(older,2);
  assert.equal([...timers.keys()][0],deadline,'repeated foreground/wake notifications cannot postpone the retry deadline');
  wanted=false;await fire();assert.equal(older,3);assert.strictEqual(state.window,original,'withdrawn demand cannot merge a late recovered page');assert.equal(state.error,null);
  await fire();assert.equal(older,3,'withdrawn demand is never automatically repeated');assert.equal(newer,1,'ordinary follow can resume after withdrawal');
  await reader.dispose();assert.equal(timers.size,0);
 }
 for(const message of ['unreadable history','permission denied']){
  let reads=0,state,serial=0;const timers=new Map();
  const reader=historyReader({page:async()=>{if(++reads===1)return page(false);throw Error(message);},dispose(){}},s=>state=s,()=>true,
   {schedule(run){const id=++serial;timers.set(id,run);return id;},cancel(id){timers.delete(id)}},true);
  await reader.start();const original=state.window;await reader.older();assert.strictEqual(state.window,original);assert(state.error);assert.equal(reads,2);assert.equal(timers.size,0);
  reader.wake();reader.resume();await tick();assert.equal(reads,2,'permanent failures cannot trigger automatic reads');await reader.dispose();
 }
 for(const cause of ['TimeoutError','TypeError']){
  let reads=0;
  const result=await readHistoryWithRetry(async()=>{if(++reads===1)throw new Error('localized transport failure',{cause:new DOMException('fixture',cause)});return 'recovered'},new AbortController().signal,async()=>{});
  assert.equal(result,'recovered');assert.equal(reads,2);
 }
 let refused=0;await assert.rejects(readHistoryWithRetry(async()=>{refused++;throw Object.assign(new Error('temporary failure'),{status:403})},new AbortController().signal));assert.equal(refused,1);
 const stopped=new AbortController();let reads=0;
 assert.equal(await readHistoryWithRetry(async()=>{reads++;throw Error('temporary error')},stopped.signal,async()=>stopped.abort()),null);assert.equal(reads,1);
 console.log('PASS history retry: prefetch reuse, failed-before/during wait, finite failure, cancellation and terminal source errors');
}finally{rmSync(dir,{recursive:true,force:true});}
