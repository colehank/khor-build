// Snapshot protocol only, not renderer timing or a native pass.
import assert from 'node:assert/strict';
import {startCapture} from './installed-gui/sampler.mjs';
const saved=globalThis.window,one={request:1,stage:'control.mount',at:1},two={request:2,stage:'frame',at:2,duration:16},three={request:3,stage:'frame',at:3,duration:16};
const value=(samples,extra={})=>({schema:1,units:'ms',timeOrigin:123,limit:4096,samples,...extra});
const page={evaluate:async(run,arg)=>run(arg)};
try{
 const requested=[];
 globalThis.window={__khorPerformance:{start:()=>value([one],{cursor:1}),snapshot:after=>{requested.push(after);return value([two],{cursor:2,dropped:0})},stop:()=>value([two,three],{cursor:3})}};
 const current=await startCapture(page);await current.collect();const trace=await current.stop();assert.deepEqual(requested,[1]);assert.deepEqual(trace.samples,[one,two,three],'initial and evicted facts survive incremental exports');assert.equal(current.collections,1);
 window.__khorPerformance={start:()=>value([one]),snapshot:after=>{assert.equal(after,undefined);return value([one,two])},stop:()=>value([one,two,three])};
 const legacy=await startCapture(page);await legacy.collect();assert.deepEqual((await legacy.stop()).samples,[one,two,three],'old installed samplers keep their bounded snapshot protocol');
 window.__khorPerformance={start:()=>value([],{cursor:0}),snapshot:()=>value([two],{cursor:5000,dropped:904}),stop:()=>value([two],{cursor:5000})};
 const overflow=await startCapture(page);await assert.rejects(overflow.collect(),/overflowed/);await assert.rejects(overflow.stop(),/overflowed/);
 window.__khorPerformance={start:()=>value([],{cursor:0}),snapshot:()=>value([],{cursor:0}),stop:()=>value([two],{cursor:5000})};
 const finalOverflow=await startCapture(page);await assert.rejects(finalOverflow.stop(),/overflowed/,'the final full snapshot cannot hide ring loss');
 const activeTimers=()=>process.getActiveResourcesInfo().filter(type=>type==='Timeout').length;
 const beforeTimers=activeTimers(),cancel=new AbortController();window.__khorPerformance={start:()=>value([]),snapshot:()=>value([]),stop:()=>value([])};
 const cancelled=await startCapture(page,{signal:cancel.signal});assert.equal(activeTimers(),beforeTimers+1);cancel.abort();assert.equal(activeTimers(),beforeTimers,'deadline clears the live export interval before awaiting a stuck renderer');await cancelled.stop();
 let resolveStart;const lateCancel=new AbortController(),latePage={evaluate:()=>new Promise(resolve=>{resolveStart=resolve})},late=startCapture(latePage,{signal:lateCancel.signal});lateCancel.abort();resolveStart(value([]));await assert.rejects(late,error=>error.name==='AbortError');assert.equal(activeTimers(),beforeTimers,'a late renderer start cannot create an orphan interval after timeout');
}finally{if(saved===undefined)delete globalThis.window;else globalThis.window=saved;}
console.log('PASS incremental and legacy sampler exports, retained initial facts and explicit trace-overrun refusal (not native acceptance)');
