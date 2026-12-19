// Pure numeric reduction tests, never native installed acceptance.
import assert from 'node:assert/strict';
import {summarizeReading,validateReadingMetrics} from './installed-gui/reading-metrics.mjs';
import {anonymousStages} from './installed-gui/sampler.mjs';
const frame=(at,duration=16)=>({stage:'frame',at,duration,request:at});
const trace={schema:1,units:'ms',samples:[frame(16),frame(32),frame(48),{stage:'reading.pointer',at:200},frame(210,1000),{stage:'reading.wheel',at:900},frame(916),frame(932),{stage:'reading.scroll',at:940},frame(2500,999),
 {stage:'cache.size',at:1000,bytes:8*1024*1024,count:128},{stage:'cache.hit',at:1010},{stage:'page.parse',history:true,at:1100,count:100,bytes:180,duration:2},{stage:'page.parse',history:false,at:1101,count:999,bytes:999,duration:1},{stage:'page.merge',at:1102,bytes:1000,duration:3}]};
const options={baselineEnd:100,rounds:[{iteration:0,started:150,openedAt:700,exerciseStarted:800,ended:2700}]};
const metrics=summarizeReading(trace,options);assert.equal(metrics.baselineFrameMs,16);assert.equal(metrics.frames.n,2);assert.equal(metrics.frames.max,16);assert.equal(metrics.rounds[0].httpHistoryContentLengthBytes,180);assert.equal(metrics.rounds[0].jsonCodeUnits,100);assert.equal(metrics.rounds[0].mergedEncodedBytes,1000);validateReadingMetrics(metrics,{repetitions:1});
const slow=structuredClone(trace);slow.samples.find(sample=>sample.at===932).duration=64;
assert.throws(()=>validateReadingMetrics(summarizeReading(slow,options),{repetitions:1}),/1.5T/);
const large=structuredClone(trace);large.samples.find(sample=>sample.stage==='cache.size').bytes++;
assert.throws(()=>validateReadingMetrics(summarizeReading(large,options),{repetitions:1}),/8 MiB/);
assert.throws(()=>validateReadingMetrics(metrics,{repetitions:1,expectCacheHits:true}),/revisit/);
assert.throws(()=>validateReadingMetrics(metrics,{repetitions:1,expectEviction:true}),/eviction/);
assert.deepEqual(anonymousStages({schema:1,role:'irrelevant',stages:[{stage:'dsh_prefix_scan',count:1,total_bytes:4096,source_path:'must not export',related:'must not export'}]}),{schema:1,stages:[{stage:'dsh_prefix_scan',count:1,total_bytes:4096}]});
console.log('PASS reading metrics: real-input interval selection, idle/wait separation, payload units, frame/cache gates and anonymous backend counters');

// The control must speak HTTP and close keep-alive sockets after a failed trial.
{
 const {staticScrollServer}=await import('./installed-gui/scroll-control.mjs');
 const {once}=await import('node:events');
 const server=staticScrollServer(640,480);
 server.listen(0,'127.0.0.1');await once(server,'listening');
 try{
  const origin='http://127.0.0.1:'+server.address().port;
  const response=await fetch(origin+'/scroll-control.html',{signal:AbortSignal.timeout(3000)});
  assert.equal(response.status,200);
  assert.match(await response.text(),/width:640px;height:480px/);
  assert.equal((await fetch(origin+'/',{signal:AbortSignal.timeout(3000)})).status,404);
 }finally{server.close();server.closeAllConnections();}
}
