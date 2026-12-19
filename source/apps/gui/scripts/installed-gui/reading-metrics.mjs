import assert from 'node:assert/strict';
import {percentile,stats} from './sampler.mjs';
export function summarizeReading(trace,{baselineEnd,rounds}){
 const events=trace.samples,frames=events.filter(sample=>sample.stage==='frame');
 const T=percentile(frames.filter(sample=>sample.at<baselineEnd).map(sample=>sample.duration),.5);
 const allActive=[];
 const byRound=rounds.map(round=>{
  const rows=events.filter(sample=>sample.at>=round.started&&sample.at<=round.ended),inputs=rows.filter(sample=>sample.at>=(round.exerciseStarted??round.started)&&['reading.wheel','reading.key','reading.pointer'].includes(sample.stage));
  const active=rows.filter(sample=>sample.stage==='frame'&&inputs.some(input=>sample.at>=input.at&&sample.at<input.at+1600)).map(sample=>sample.duration);
  allActive.push(...active);
  const occupancy=rows.filter(sample=>sample.stage==='cache.size');
  return{iteration:round.iteration,durationMs:round.ended-round.started,frames:stats(active),gapsOver3T:T?active.filter(value=>value>3*T).length:null,
   readingInputs:inputs.length,scrollEvents:rows.filter(sample=>sample.stage==='reading.scroll').length,
   cache:{hits:rows.filter(sample=>sample.stage==='cache.hit').length,misses:rows.filter(sample=>sample.stage==='cache.miss').length,evictions:rows.filter(sample=>sample.stage==='cache.evict').length,observed:occupancy.length>0,maxBytes:occupancy.length?Math.max(...occupancy.map(sample=>sample.bytes)):null,maxKeys:occupancy.length?Math.max(...occupancy.map(sample=>sample.count)):null},
   resets:rows.filter(sample=>sample.stage==='history.reset').length,
   transportFailures:rows.filter(sample=>sample.stage==='page.transport'&&sample.result==='failed').length,
   httpHistoryContentLengthBytes:rows.filter(sample=>sample.stage==='page.parse'&&sample.history&&typeof sample.bytes==='number').reduce((sum,sample)=>sum+sample.bytes,0),
   mergedEncodedBytes:rows.filter(sample=>sample.stage==='page.merge').reduce((sum,sample)=>sum+(sample.bytes??0),0),
   jsonCodeUnits:rows.filter(sample=>sample.stage==='page.parse'&&sample.history).reduce((sum,sample)=>sum+(sample.count??0),0),
   stages:Object.fromEntries([...new Set(rows.map(sample=>sample.stage))].map(stage=>[stage,stats(rows.filter(sample=>sample.stage===stage&&typeof sample.duration==='number').map(sample=>sample.duration))]))};
 });

 return{baselineFrameMs:T,frames:stats(allActive),gapsOver3T:T?allActive.filter(value=>value>3*T).length:null,durationMs:stats(byRound.map(round=>round.durationMs)),rounds:byRound,jsonCountUnit:'UTF-16 code units from HTTP answer(); native IPC serialization is not measured here'};
}

export function validateReadingMetrics(metrics,{repetitions,allowResets=false,expectCacheHits=false,expectEviction=false}){
 assert.equal(metrics.rounds.length,repetitions);assert(metrics.baselineFrameMs>0&&metrics.frames.n>0,'no real reading input/frame samples');
 assert(metrics.frames.p95<=metrics.baselineFrameMs*1.5,'loaded reading frame P95 exceeds 1.5T');assert.equal(metrics.gapsOver3T,0,'loaded reading frame gap exceeds 3T');
 for(const round of metrics.rounds){assert(round.readingInputs>0,'round has no observed native reading input');if(!allowResets)assert.equal(round.resets,0,'unchanged source reset');if(round.cache.observed){assert(round.cache.maxBytes<=8*1024*1024,'shared cache exceeded 8 MiB');assert(round.cache.maxKeys<=128,'shared cache exceeded 128 keys');}}
 if(expectCacheHits)assert(metrics.rounds.slice(1).some(round=>round.cache.hits>0),'revisit had no verified cache reuse');
 if(expectEviction)assert(metrics.rounds.some(round=>round.cache.evictions>0),'over-budget traversal never exercised eviction');
}
