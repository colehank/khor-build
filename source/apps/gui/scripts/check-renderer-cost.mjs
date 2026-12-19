// Pure numeric/deadline regression only: no installed/native pass claim.
import assert from 'node:assert/strict';
import {rendererFields,selectRendererMetrics,rendererMetricDelta,summarizeRendererTrace,rendererCostDeadline,sampleRendererCost} from './installed-gui/renderer-cost.mjs';
const before=selectRendererMetrics({metrics:[{name:'Timestamp',value:100},{name:'TaskDuration',value:1},{name:'ScriptDuration',value:.3},
 {name:'Nodes',value:100},{name:'JSHeapUsedSize',value:2000},{name:'private-path',value:'C:/private/user'},{name:'URL',value:'secret'}]});
assert.deepEqual(Object.keys(before),['Timestamp','TaskDuration','ScriptDuration','Nodes','JSHeapUsedSize']);
assert(!JSON.stringify(before).includes('private'));
const after=selectRendererMetrics({metrics:[{name:'Timestamp',value:105},{name:'TaskDuration',value:2},{name:'ScriptDuration',value:.5},
 {name:'Nodes',value:99},{name:'JSHeapUsedSize',value:1000}]});
assert.deepEqual(rendererMetricDelta(before,after),{Timestamp:5,TaskDuration:1,ScriptDuration:.2,JSHeapUsedSize:-1000,Nodes:-1});
assert(Object.keys(after).every(key=>rendererFields.includes(key)));
assert.throws(()=>rendererMetricDelta(after,before),/generation/);
assert.throws(()=>selectRendererMetrics({metrics:[{name:'Timestamp',value:1}]}),/unsupported/);
for(const value of [NaN,Infinity,-1,'2'])assert.throws(()=>selectRendererMetrics({metrics:[{name:'Timestamp',value:2},{name:'TaskDuration',value}]}));
assert.throws(()=>selectRendererMetrics({metrics:[{name:'Timestamp',value:1},{name:'TaskDuration',value:1},{name:'TaskDuration',value:2}]}));
const trace={samples:[{stage:'frame',at:0,duration:99},{stage:'frame',at:10,duration:16},{stage:'frame',at:20,duration:32},
 {stage:'history.viewport',at:21,duration:.4},{stage:'unknown-sensitive-name',at:22,duration:.1},{stage:'page.transport',at:100,duration:99}]};
const summary=summarizeRendererTrace(trace,5,25);
assert.deepEqual(summary.frames,{n:2,p50:16,p95:32,max:32});
assert.deepEqual(summary.stages.map(row=>row.stageCode),[0,1,3]);
assert(!JSON.stringify(summary).includes('sensitive'));
assert.throws(()=>summarizeRendererTrace({samples:[{stage:'frame',at:10,duration:NaN}]},0,20));
await assert.rejects(rendererCostDeadline(()=>new Promise(()=>{}),10),/timed out/);
assert.equal(await rendererCostDeadline(()=>42,100),42);
const ident='isolated-unit-identity',records=[];let stopped=0,active=true,verified=0;
const page={evaluate:async fn=>{
 const source=fn.toString();
 if(source.includes('transport:window.__KHOR_WINDOW_TRANSPORT__'))return{transport:'tauri',sampler:true,dpr:1,width:600,height:700};
 if(source.includes('rows.find(row=>row.me)'))return ident;
 if(source.includes('!window.__khorPerformance.snapshot().enabled'))return!active;
 if(source.includes('window.__khorPerformance?.stop()')){stopped++;return;}
 throw Error('unexpected unit boundary');
}};
const secretError=Error('private path and URL must never enter numeric report');
const options={session:{send:async()=>{throw Error('must not reach CDP');}},verifyNativeTarget:async()=>{verified++;throw secretError;},
 build:{sha:'unit',version:'unit',installer:'unit'},isolatedHomeId:ident,onRecord:record=>records.push(record)};
await assert.rejects(sampleRendererCost(page,options),/stop the owning/);
assert.equal(stopped,0,'must not stop another owning capture');assert.equal(verified,0);
assert.equal(records.at(-1).completed,false);assert.equal(records.at(-1).failure.stageCode,1);
active=false;
await assert.rejects(sampleRendererCost(page,options),error=>error===secretError);
assert.equal(stopped,1);assert.equal(verified,1);assert.equal(records.at(-1).failure.stageCode,2);
assert(!JSON.stringify(records).includes('private'));assert(!JSON.stringify(records).includes('URL'));
console.log('PASS renderer allowlist/deltas/window, deadline, capture ownership, first error and fixed private failure stages');
